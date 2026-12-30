//! Following the schedule: compares what is due with what plays, whatever the clock said before.

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use log::{info, warn};
use rustmas_animator::Controller;
use webapi_model::schedule::{NextChange, Scheduled};

use super::{
    Program, ProgramError,
    cursor::Cursor,
    logic::{Inner, Plan, RETRY_AFTER, Step},
};
use crate::{
    animations::{self, LogicError as AnimationError},
    playlists::PlaylistError,
    schedule::Current,
};

/// How long it waits before trying again to start something which can't be played.
const RETRY_SCHEDULED_AFTER: Duration = Duration::from_secs(300);

/// When the clock is set back by more than this, times computed before don't count.
const CLOCK_TOLERANCE: TimeDelta = TimeDelta::minutes(1);

/// How long it counts that there is no next change, as this is only looked for some time ahead.
const NO_CHANGE_FOR: TimeDelta = TimeDelta::hours(1);

/// What was changed by hand goes on until the next change of the schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hold {
    /// `None` if there is no next change: until the user ends it.
    pub until: Option<DateTime<Utc>>,
}

/// What clients are told about following the schedule, and what is needed after a restart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScheduleState {
    /// The schedule is followed and not empty.
    pub active: bool,
    pub hold: Option<Hold>,
    pub next_change: Option<NextChange>,
}

/// What is due from a time to the next change.
struct Forecast {
    from: DateTime<Utc>,
    /// `None` if the lights are off.
    due: Option<Scheduled>,
    next: Option<(DateTime<Utc>, Option<Scheduled>)>,
}

impl Forecast {
    fn new(schedule: &Current, now: DateTime<Utc>) -> Self {
        let next = schedule.rules.next_change(now);
        Self {
            from: now,
            due: schedule.rules.due(now).cloned(),
            next: next.map(|(at, plays)| (at, plays.cloned())),
        }
    }

    fn holds_at(&self, now: DateTime<Utc>) -> bool {
        let until = match &self.next {
            Some((at, _)) => *at,
            None => self.from + NO_CHANGE_FOR,
        };
        (self.from..until).contains(&now)
    }

    fn hold(&self) -> Hold {
        Hold {
            until: self.next.as_ref().map(|(at, _)| *at),
        }
    }
}

#[derive(Default)]
pub struct Following {
    hold: Option<Hold>,
    forecast: Option<Forecast>,
    /// The time when it last looked.
    seen: Option<DateTime<Utc>>,
    /// What was started last, and when it may be tried again, in steady time.
    tried: Option<(Option<Scheduled>, Duration)>,
}

impl Following {
    /// What is due now. `None` if the schedule doesn't decide what plays.
    fn update(&mut self, schedule: &Current, now: DateTime<Utc>) -> Option<Option<Scheduled>> {
        let set_back = self.seen.is_some_and(|seen| now < seen - CLOCK_TOLERANCE);
        self.seen = Some(now);
        if !schedule.is_active() {
            self.hold = None;
            self.forecast = None;
            return None;
        }
        if !self.forecast.as_ref().is_some_and(|f| f.holds_at(now)) {
            self.forecast = Some(Forecast::new(schedule, now));
        }
        let forecast = self.forecast.as_ref()?;
        if let Some(hold) = &mut self.hold {
            if set_back {
                *hold = forecast.hold();
            }
            if hold.until.is_none_or(|until| now < until) {
                return None;
            }
            self.hold = None;
            self.tried = None;
        }
        Some(forecast.due.clone())
    }

    /// Someone picked something, or turned the lights off.
    fn changed_by_hand(
        &mut self,
        schedule: &Current,
        now: DateTime<Utc>,
        choice: Option<Scheduled>,
    ) {
        self.update(schedule, now);
        self.tried = None;
        self.hold = self
            .forecast
            .as_ref()
            .filter(|forecast| forecast.due != choice)
            .map(Forecast::hold);
    }

    fn state(&self, schedule: &Current) -> ScheduleState {
        let next = self.forecast.as_ref().and_then(|f| f.next.as_ref());
        ScheduleState {
            active: schedule.is_active(),
            hold: self.hold,
            next_change: next.map(|(at, plays)| NextChange {
                timestamp: at.timestamp(),
                at: schedule.rules.format(*at),
                plays: plays.clone(),
            }),
        }
    }
}

fn what_plays(inner: &Inner, animation: Option<String>) -> Option<Scheduled> {
    match &inner.playing {
        Some(playing) => Some(Scheduled::Playlist {
            playlist_id: playing.playlist.id,
        }),
        None => animation.map(|animation_id| Scheduled::Animation { animation_id }),
    }
}

impl Program {
    /// Finds out what is due and publishes it. The controller is locked.
    fn update_schedule(&self, inner: &mut Inner) -> Option<Option<Scheduled>> {
        let schedule = self.schedule.current();
        let due = inner.following.update(&schedule, self.clock.now());
        self.state
            .schedule_state_changed(inner.following.state(&schedule));
        due
    }

    pub(super) fn hold(&self, inner: &mut Inner, choice: Option<Scheduled>) {
        let schedule = self.schedule.current();
        inner
            .following
            .changed_by_hand(&schedule, self.clock.now(), choice);
        self.state
            .schedule_state_changed(inner.following.state(&schedule));
    }

    /// The rules have changed, or whether they are followed. Has to be called before the controller is
    /// unlocked.
    pub async fn schedule_changed(&self, controller: &Controller) {
        let animation = controller.current_animation_id().await;
        let mut inner = self.inner();
        // Whatever the schedule is starting may not be due anymore.
        inner.generation += 1;
        let plays = what_plays(&inner, animation);
        let following = &mut inner.following;
        following.forecast = None;
        following.tried = None;
        if following.hold.is_some() {
            // It goes on until the next change, which may be another one now.
            following.changed_by_hand(&self.schedule.current(), self.clock.now(), plays);
        }
        self.update_schedule(&mut inner);
        drop(inner);
        self.wake.notify_one();
    }

    /// What was changed by hand ends. Has to be called while the controller is locked.
    pub fn return_to_schedule(&self, _controller: &Controller) {
        let mut inner = self.inner();
        inner.following.hold = None;
        inner.following.tried = None;
        self.update_schedule(&mut inner);
        drop(inner);
        self.wake.notify_one();
    }

    /// Continues with what was changed by hand before a restart. Tells whether what played then may go
    /// on now: otherwise something else is due.
    pub fn restore_schedule(&self, hold: Option<Hold>, played: Option<&Scheduled>) -> bool {
        let mut inner = self.inner();
        inner.following.hold = hold;
        self.update_schedule(&mut inner)
            .is_none_or(|due| due.as_ref() == played)
    }

    /// Starts what is due according to the schedule, unless it plays already.
    pub(super) async fn follow_schedule(&self) {
        // Otherwise someone else is starting something.
        let Ok(_starting) = self.starting.try_lock() else {
            return;
        };
        let (due, generation) = {
            let controller = self.controller.lock().await;
            let animation = controller.current_animation_id().await;
            let dark = animation.is_none();
            let mut inner = self.inner();
            let Some(due) = self.update_schedule(&mut inner) else {
                return;
            };
            if controller.lights_reserved() || what_plays(&inner, animation) == due {
                return;
            }
            let now = self.clock.steady();
            if let Some((tried, retry_at)) = &inner.following.tried
                && *tried == due
                && now < *retry_at
            {
                return;
            }
            if dark {
                // Before something else starts, or nobody would get to know.
                animations::publish_failure(&controller, &self.state);
            }
            inner.following.tried = Some((due.clone(), now + RETRY_SCHEDULED_AFTER));
            (due, inner.generation)
        };
        let result = match &due {
            None => self.start_nothing(generation).await,
            Some(Scheduled::Playlist { playlist_id }) => {
                self.start_scheduled_playlist(*playlist_id, generation)
                    .await
            }
            Some(Scheduled::Animation { animation_id }) => {
                self.start_scheduled_animation(animation_id, generation)
                    .await
            }
        };
        match result {
            Ok(()) => info!("The schedule has started {}", describe(due.as_ref())),
            Err(ProgramError::Superseded | ProgramError::LightsReserved) => {
                self.inner().following.tried = None;
            }
            Err(e @ (ProgramError::Internal(_) | ProgramError::Playlist(_))) => {
                warn!(
                    "Cannot start {}, trying again later: {e}",
                    describe(due.as_ref())
                );
                let retry_at = self.clock.steady() + RETRY_AFTER;
                if let Some(tried) = &mut self.inner().following.tried {
                    tried.1 = retry_at;
                }
            }
            Err(e) => {
                warn!(
                    "Cannot start {}, trying again later: {e}",
                    describe(due.as_ref())
                );
                // What played before isn't due anymore.
                if let Err(e) = self.start_nothing(generation).await {
                    info!("The lights are not turned off: {e}");
                }
            }
        }
    }

    /// Turns the lights off.
    async fn start_nothing(&self, generation: u64) -> Result<(), ProgramError> {
        let controller = self.controller.lock().await;
        if self.inner().generation != generation {
            return Err(ProgramError::Superseded);
        }
        if controller.current_animation_id().await.is_some() {
            self.animations.turn_off(&controller).await?;
        } else if self.inner().playing.is_some() {
            self.state.playlist_state_changed(None);
        }
        let mut inner = self.inner();
        inner.generation += 1;
        inner.playing = None;
        Ok(())
    }

    async fn start_scheduled_playlist(
        &self,
        playlist: u64,
        generation: u64,
    ) -> Result<(), ProgramError> {
        let playlist = match self.playlists.get(playlist).await {
            Err(PlaylistError::NoSuchPlaylist) => return Err(ProgramError::NothingPlayable),
            playlist => playlist?,
        };
        let cursor = Cursor::new(&playlist, None, &mut self.inner().random);
        self.start(Plan {
            generation,
            playlist,
            cursor,
            step: Step::Here,
            by_hand: false,
        })
        .await
    }

    /// With its saved values.
    async fn start_scheduled_animation(
        &self,
        animation: &str,
        generation: u64,
    ) -> Result<(), ProgramError> {
        loop {
            let values = self.parameters.saved(animation).await.unwrap_or_default();
            let prepared = self.animations.prepare(animation, values).await;
            let controller = self.controller.lock().await;
            if self.inner().generation != generation {
                return Err(ProgramError::Superseded);
            }
            if controller.lights_reserved() {
                return Err(ProgramError::LightsReserved);
            }
            let prepared = prepared?;
            if !self.animations.is_current(&prepared) {
                // The positions of the lights have changed.
                continue;
            }
            self.animations.start(prepared, &controller, None).await?;
            let mut inner = self.inner();
            inner.generation += 1;
            inner.playing = None;
            return Ok(());
        }
    }
}

impl From<AnimationError> for ProgramError {
    fn from(error: AnimationError) -> Self {
        match error {
            AnimationError::LightsReserved => ProgramError::LightsReserved,
            AnimationError::InternalError(e) => ProgramError::Internal(e),
            error => ProgramError::Animation(error),
        }
    }
}

fn describe(due: Option<&Scheduled>) -> String {
    match due {
        None => "nothing: the lights are off".into(),
        Some(Scheduled::Playlist { playlist_id }) => format!("the playlist {playlist_id}"),
        Some(Scheduled::Animation { animation_id }) => format!("the animation {animation_id}"),
    }
}
