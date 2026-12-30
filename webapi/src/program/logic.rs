use std::{
    sync::{Mutex, MutexGuard},
    time::Duration,
};

use actix_web::web;
use log::{info, warn};
use rustmas_animator::Controller;
use tokio::{sync::Notify, task::JoinHandle, time::sleep};
use webapi_model::{
    playlists::{Playlist, PlaylistEntry},
    schedule::Scheduled,
};

use super::{cursor::Cursor, schedule::Following};
use crate::{
    AnimationController,
    animations::{self, LogicError as AnimationError},
    clock::{Countdown, SharedClock},
    parameters,
    playlists::{self, PlaylistError},
    random::SplitMix64,
    schedule,
    state::SharedState,
};

/// How often it checks whether something is due.
pub const TICK: Duration = Duration::from_millis(250);

/// How long it waits after an error which isn't the fault of an animation, such as of the database.
pub(super) const RETRY_AFTER: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
pub enum ProgramError {
    #[error("no playlist is playing")]
    NotPlaying,

    #[error("the lights are reserved")]
    LightsReserved,

    #[error("none of the animations in the playlist can be played")]
    NothingPlayable,

    #[error("something else has been started meanwhile")]
    Superseded,

    #[error(transparent)]
    Playlist(#[from] PlaylistError),

    #[error(transparent)]
    Animation(AnimationError),

    #[error("{0}")]
    Internal(String),
}

/// What clients are told about the playlist which plays, and what is needed to continue it after a
/// restart.
#[derive(Clone)]
pub struct PlaylistState {
    pub playlist_id: u64,
    pub playlist_name: String,
    pub entry_id: u64,
    /// The place of the entry in the playlist, from 1.
    pub position: usize,
    pub entry_count: usize,
    pub countdown: Countdown,
    pub paused: bool,
    /// The lights are reserved.
    pub waiting: bool,
    /// The entries of this round.
    pub order: Vec<u64>,
    pub failed: Vec<u64>,
}

impl PlaylistState {
    pub fn seconds_left(&self) -> u32 {
        self.countdown.left().as_secs_f64().ceil() as u32
    }
}

pub(super) struct Playing {
    pub(super) playlist: Playlist,
    cursor: Cursor,
    /// The entry which plays, which may have been removed from the playlist.
    entry: PlaylistEntry,
    countdown: Countdown,
    paused: bool,
    waiting: bool,
    /// The entry was removed from the playlist, and the cursor is at the one to go on with.
    removed: bool,
}

fn place(playlist: &Playlist, entry: u64) -> Option<usize> {
    playlist.entries.iter().position(|e| e.id == entry)
}

impl Playing {
    fn start(
        playlist: Playlist,
        cursor: Cursor,
        entry: PlaylistEntry,
        clock: &SharedClock,
    ) -> Self {
        let length = Duration::from_secs(entry.duration_seconds.into());
        Self {
            playlist,
            cursor,
            entry,
            countdown: Countdown::start(clock, length),
            paused: false,
            waiting: false,
            removed: false,
        }
    }

    fn update_countdown(&mut self) {
        self.countdown.set_running(!self.paused && !self.waiting);
    }

    fn state(&self) -> PlaylistState {
        PlaylistState {
            playlist_id: self.playlist.id,
            playlist_name: self.playlist.name.clone(),
            entry_id: self.entry.id,
            position: place(&self.playlist, self.entry.id).map_or(0, |i| i + 1),
            entry_count: self.playlist.entries.len(),
            countdown: self.countdown.clone(),
            paused: self.paused,
            waiting: self.waiting,
            order: self.cursor.order().to_vec(),
            failed: self.cursor.failed().iter().copied().collect(),
        }
    }
}

pub(super) struct Inner {
    /// Grows whenever something decides what plays. What was being loaded before is out of date.
    pub(super) generation: u64,
    pub(super) playing: Option<Playing>,
    pub(super) random: SplitMix64,
    pub(super) following: Following,
    /// Nothing is started by itself before this time.
    retry_at: Duration,
}

/// Which entry to start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    Here,
    Next,
    Previous,
}

/// Where a playlist was before a restart.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredPlaylist {
    pub playlist_id: u64,
    pub entry_id: u64,
    pub seconds_left: u32,
    pub paused: bool,
    pub order: Vec<u64>,
    pub failed: Vec<u64>,
}

impl From<&PlaylistState> for StoredPlaylist {
    fn from(state: &PlaylistState) -> Self {
        Self {
            playlist_id: state.playlist_id,
            entry_id: state.entry_id,
            seconds_left: state.seconds_left(),
            paused: state.paused,
            order: state.order.clone(),
            failed: state.failed.clone(),
        }
    }
}

/// An entry to look for and start.
pub(super) struct Plan {
    /// The generation the plan was made in.
    pub(super) generation: u64,
    pub(super) playlist: Playlist,
    pub(super) cursor: Cursor,
    pub(super) step: Step,
    /// Someone picked the playlist, which goes on instead of the schedule.
    pub(super) by_hand: bool,
}

pub struct Program {
    pub(super) controller: web::Data<AnimationController>,
    pub(super) animations: web::Data<animations::Logic>,
    pub(super) parameters: web::Data<parameters::Logic>,
    pub(super) playlists: web::Data<playlists::Logic>,
    pub(super) schedule: web::Data<schedule::Logic>,
    pub(super) state: SharedState,
    pub(super) clock: SharedClock,
    /// Changed only while the controller is locked, and never locked for long.
    inner: Mutex<Inner>,
    /// Held while entries are loaded and started, so that two requests make two steps. Locked before
    /// the controller.
    pub(super) starting: tokio::sync::Mutex<()>,
    pub(super) wake: Notify,
}

impl Program {
    pub fn new(
        controller: web::Data<AnimationController>,
        (animations, parameters): (web::Data<animations::Logic>, web::Data<parameters::Logic>),
        playlists: web::Data<playlists::Logic>,
        schedule: web::Data<schedule::Logic>,
        state: SharedState,
        clock: SharedClock,
    ) -> Self {
        Self {
            controller,
            animations,
            parameters,
            playlists,
            schedule,
            state,
            clock,
            inner: Mutex::new(Inner {
                generation: 0,
                playing: None,
                random: SplitMix64::from_entropy(),
                following: Following::default(),
                retry_at: Duration::ZERO,
            }),
            starting: tokio::sync::Mutex::default(),
            wake: Notify::new(),
        }
    }

    pub(super) fn inner(&self) -> MutexGuard<'_, Inner> {
        // Nothing panics while holding the lock and leaves it inconsistent.
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Goes on after a restart where the playlist was, if the entry is still in it and has the
    /// animation given. Returns the values of the entry. The animation has to be started by the
    /// caller; if it can't be, the next entry follows.
    pub async fn restore(
        &self,
        stored: StoredPlaylist,
        animation_id: &str,
    ) -> Result<Option<(PlaylistState, PlaylistEntry)>, PlaylistError> {
        let playlist = match self.playlists.get(stored.playlist_id).await {
            Err(PlaylistError::NoSuchPlaylist) => return Ok(None),
            playlist => playlist?,
        };
        let mut inner = self.inner();
        let entry = playlist
            .entries
            .iter()
            .find(|e| e.id == stored.entry_id && e.animation_id == animation_id)
            .cloned();
        let cursor = Cursor::restore(
            &playlist,
            stored.order,
            stored.failed.into_iter().collect(),
            stored.entry_id,
            &mut inner.random,
        );
        let (Some(entry), Some(cursor)) = (entry, cursor) else {
            return Ok(None);
        };
        let mut playing = Playing::start(playlist, cursor, entry.clone(), &self.clock);
        playing.countdown = Countdown::with_left(
            &self.clock,
            Duration::from_secs(entry.duration_seconds.into()),
            Duration::from_secs(stored.seconds_left.into()),
        );
        playing.paused = stored.paused;
        playing.update_countdown();
        let state = playing.state();
        inner.playing = Some(playing);
        Ok(Some((state, entry)))
    }

    /// Runs until the task is aborted.
    pub fn run(program: web::Data<Self>, tick: Duration) -> JoinHandle<()> {
        tokio::spawn(async move {
            let mut stopped = program.controller.lock().await.stopped_animation();
            loop {
                program.tick().await;
                tokio::select! {
                    () = sleep(tick) => {}
                    () = program.wake.notified() => {}
                    changed = stopped.changed() => if changed.is_err() {
                        return;
                    }
                }
            }
        })
    }

    /// The entry which plays with the values it has in the playlist.
    pub fn entry(&self) -> Option<PlaylistEntry> {
        self.inner().playing.as_ref().map(|p| p.entry.clone())
    }

    /// What to publish about the playlist which plays.
    pub fn playlist_state(&self) -> Option<PlaylistState> {
        self.inner().playing.as_ref().map(Playing::state)
    }

    /// Someone picked an animation, or turned the lights off (`None`), which ends the playlist. Has to
    /// be called before the controller is unlocked.
    pub fn changed_by_hand(&self, _controller: &Controller, animation: Option<String>) {
        let mut inner = self.inner();
        inner.generation += 1;
        inner.playing = None;
        let choice = animation.map(|animation_id| Scheduled::Animation { animation_id });
        self.hold(&mut inner, choice);
    }

    /// Plays a playlist, from the given entry or the first one. If none of its entries can be played,
    /// what played before goes on.
    pub async fn play(&self, playlist: u64, entry: Option<u64>) -> Result<(), ProgramError> {
        {
            let controller = self.controller.lock().await;
            if controller.lights_reserved() {
                return Err(ProgramError::LightsReserved);
            }
            // Whatever is being started by now isn't wanted anymore.
            self.inner().generation += 1;
        }
        let _starting = self.starting.lock().await;
        let playlist = self.playlists.get(playlist).await?;
        if entry.is_some_and(|entry| place(&playlist, entry).is_none()) {
            return Err(PlaylistError::NoSuchEntry.into());
        }
        let plan = {
            let mut inner = self.inner();
            Plan {
                generation: inner.generation,
                cursor: Cursor::new(&playlist, entry, &mut inner.random),
                playlist,
                step: Step::Here,
                by_hand: true,
            }
        };
        self.start(plan).await
    }

    pub async fn next(&self) -> Result<(), ProgramError> {
        self.step(Step::Next).await
    }

    pub async fn previous(&self) -> Result<(), ProgramError> {
        self.step(Step::Previous).await
    }

    async fn step(&self, step: Step) -> Result<(), ProgramError> {
        let _starting = self.starting.lock().await;
        let plan = {
            let controller = self.controller.lock().await;
            if controller.lights_reserved() {
                return Err(ProgramError::LightsReserved);
            }
            let inner = self.inner();
            let playing = inner.playing.as_ref().ok_or(ProgramError::NotPlaying)?;
            Plan {
                generation: inner.generation,
                playlist: playing.playlist.clone(),
                cursor: playing.cursor.clone(),
                step: if playing.removed { Step::Here } else { step },
                by_hand: false,
            }
        };
        self.start(plan).await
    }

    /// Stays on the entry which plays, or goes on with the playlist.
    pub async fn set_paused(&self, paused: bool) -> Result<(), ProgramError> {
        let _controller = self.controller.lock().await;
        let state = {
            let mut inner = self.inner();
            let playing = inner.playing.as_mut().ok_or(ProgramError::NotPlaying)?;
            playing.paused = paused;
            playing.update_countdown();
            let state = playing.state();
            inner.generation += 1;
            state
        };
        self.state.playlist_state_changed(Some(state));
        self.wake.notify_one();
        Ok(())
    }

    /// A playlist has been changed. If it plays, it goes on with the current entry, or the one which
    /// takes its place. Has to be called before the controller is unlocked.
    pub fn playlist_changed(&self, _controller: &Controller, playlist: &Playlist) {
        let (state, saved) = {
            let mut inner = self.inner();
            let Inner {
                generation,
                playing,
                random,
                ..
            } = &mut *inner;
            let Some(playing) = playing.as_mut().filter(|p| p.playlist.id == playlist.id) else {
                return;
            };
            *generation += 1;
            // Once removed, an entry doesn't come back.
            playing.removed |= !playing.cursor.update(playlist, random);
            playing.playlist = playlist.clone();
            let mut saved = None;
            if let Some(entry) = playlist.entries.iter().find(|e| e.id == playing.entry.id) {
                playing
                    .countdown
                    .set_length(Duration::from_secs(entry.duration_seconds.into()));
                saved = (entry.values != playing.entry.values).then(|| entry.values.clone());
                playing.entry = entry.clone();
            }
            (playing.state(), saved)
        };
        self.state.playlist_state_changed(Some(state));
        if let Some(saved) = saved {
            self.state.saved_values_changed(saved);
        }
        self.wake.notify_one();
    }

    /// As [`Self::playlist_changed`]. If it plays, the lights turn off.
    pub fn playlist_deleted(&self, controller: &Controller, playlist: u64) {
        let playing = self
            .inner()
            .playing
            .as_ref()
            .filter(|p| p.playlist.id == playlist)
            .map(|p| p.playlist.clone());
        if let Some(playlist) = playing {
            let empty = Playlist {
                entries: vec![],
                ..playlist
            };
            self.playlist_changed(controller, &empty);
        }
    }

    /// Does what is due.
    pub async fn tick(&self) {
        self.follow_schedule().await;
        let Some(plan) = self.due().await else {
            return;
        };
        // Someone else is starting something.
        let Ok(_starting) = self.starting.try_lock() else {
            return;
        };
        let generation = plan.generation;
        let result = self.start(plan).await;
        match result {
            Ok(()) | Err(ProgramError::Superseded | ProgramError::LightsReserved) => {}
            Err(
                ProgramError::NothingPlayable
                | ProgramError::Playlist(PlaylistError::NoSuchPlaylist),
            ) => self.give_up(generation).await,
            Err(e) => {
                warn!("Cannot go on with the playlist, trying again later: {e}");
                self.inner().retry_at = self.clock.steady() + RETRY_AFTER;
            }
        }
    }

    /// Keeps the countdown in step with the lights, and finds out whether it is time for another
    /// entry.
    async fn due(&self) -> Option<Plan> {
        // Without a playlist there is nothing to do, so the controller isn't locked for nothing.
        self.inner().playing.as_ref()?;
        let controller = self.controller.lock().await;
        let reserved = controller.lights_reserved();
        let dark = controller.current_animation_id().await.is_none();
        if dark {
            // Before another entry starts, or nobody would get to know.
            animations::publish_failure(&controller, &self.state);
        }

        let mut inner = self.inner();
        let retry_at = inner.retry_at;
        let generation = inner.generation;
        let playing = inner.playing.as_mut()?;
        if playing.waiting != reserved {
            playing.waiting = reserved;
            playing.update_countdown();
            self.state.playlist_state_changed(Some(playing.state()));
        }
        if reserved || self.clock.steady() < retry_at {
            return None;
        }
        let step = if playing.removed {
            Step::Here
        } else if dark {
            playing.cursor.fail();
            Step::Next
        } else if !playing.paused && playing.countdown.left().is_zero() {
            Step::Next
        } else {
            return None;
        };
        Some(Plan {
            generation,
            playlist: playing.playlist.clone(),
            cursor: playing.cursor.clone(),
            step,
            by_hand: false,
        })
    }

    /// Starts the entry of the plan, or the first one after it which can be played. The caller holds
    /// the lock `starting`.
    pub(super) async fn start(&self, plan: Plan) -> Result<(), ProgramError> {
        let Plan {
            generation,
            mut playlist,
            mut cursor,
            mut step,
            by_hand,
        } = plan;
        loop {
            let entry = {
                let random = &mut self.inner().random;
                match step {
                    Step::Here => cursor.current(),
                    Step::Next => cursor.next(random),
                    Step::Previous => cursor.previous(),
                }
            };
            let entry = entry
                .and_then(|id| playlist.entries.iter().find(|e| e.id == id))
                .cloned()
                .ok_or(ProgramError::NothingPlayable)?;
            // After a failure it goes on in the same direction.
            let onward = if step == Step::Here { Step::Next } else { step };

            let prepared = self
                .animations
                .prepare(&entry.animation_id, entry.values.clone())
                .await;
            let controller = self.controller.lock().await;
            if self.inner().generation != generation {
                return Err(ProgramError::Superseded);
            }
            // Before looking at the result: nothing has been wrong with the entry then.
            if controller.lights_reserved() {
                return Err(ProgramError::LightsReserved);
            }
            let current = self.playlists.get(playlist.id).await?;
            if current.revision != playlist.revision {
                let remains = cursor.update(&current, &mut self.inner().random);
                let same = remains
                    && current
                        .entries
                        .iter()
                        .any(|e| e.id == entry.id && e.values == entry.values);
                playlist = current;
                if !same {
                    step = Step::Here;
                    continue;
                }
            }
            let result = match prepared {
                Ok(prepared) if !self.animations.is_current(&prepared) => {
                    // The positions of the lights have changed.
                    step = Step::Here;
                    continue;
                }
                Ok(prepared) => {
                    let playing = Playing::start(
                        playlist.clone(),
                        cursor.clone(),
                        entry.clone(),
                        &self.clock,
                    );
                    self.animations
                        .start(prepared, &controller, Some(playing.state()))
                        .await
                        .map(|_| playing)
                }
                Err(e) => Err(e),
            };
            match result {
                Ok(playing) => {
                    let mut inner = self.inner();
                    inner.generation += 1;
                    inner.playing = Some(playing);
                    if by_hand {
                        let playlist_id = playlist.id;
                        self.hold(&mut inner, Some(Scheduled::Playlist { playlist_id }));
                    }
                    return Ok(());
                }
                Err(AnimationError::LightsReserved) => return Err(ProgramError::LightsReserved),
                Err(AnimationError::InternalError(e)) => return Err(ProgramError::Internal(e)),
                Err(e) => {
                    warn!(
                        "Skipping {} in the playlist {:?}: {e}",
                        entry.animation_id, playlist.name
                    );
                    cursor.fail();
                    step = onward;
                }
            }
        }
    }

    /// Nothing in the playlist can be played, so it ends and the lights turn off.
    async fn give_up(&self, generation: u64) {
        let controller = self.controller.lock().await;
        if self.inner().generation != generation {
            return;
        }
        let dark = controller.current_animation_id().await.is_none();
        if !dark && let Err(e) = self.animations.turn_off(&controller).await {
            // Tried again with the next tick.
            info!("Cannot turn the lights off yet: {e}");
            return;
        }
        let Some(playing) = self.inner().playing.take() else {
            return;
        };
        self.inner().generation += 1;
        self.state.playlist_state_changed(None);
        if playing.playlist.entries.is_empty() {
            info!(
                "The playlist {:?} has no entries anymore, the lights are off",
                playing.playlist.name
            );
        } else {
            warn!(
                "Nothing in the playlist {:?} can be played, the lights are off",
                playing.playlist.name
            );
        }
    }
}
