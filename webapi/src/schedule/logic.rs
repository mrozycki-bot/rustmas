use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use webapi_model::schedule::{
    DEFAULT_PREVIEW_DAYS, MAX_PREVIEW_DAYS, PreviewScheduleRequest, Problem, ProblemKind,
    ReplaceScheduleRequest, Rule, Schedule, SchedulePreview, Scheduled,
};

use super::{Rules, storage::Storage};
use crate::{clock::SharedClock, db::SharedDbConnection};

/// Far more than anyone needs, so that a schedule can't keep the backend busy.
const MAX_RULES: usize = 50;

#[derive(Debug, thiserror::Error)]
pub enum ScheduleError {
    #[error("the schedule has been changed by someone else")]
    Stale,

    #[error("a schedule can't have more than {MAX_RULES} rules")]
    TooManyRules,

    #[error("{}", describe(.0))]
    Invalid(Vec<Problem>),

    #[error("a preview can't have more than {MAX_PREVIEW_DAYS} days")]
    TooManyDays,

    #[error("{0}")]
    Internal(String),
}

impl From<sqlx::Error> for ScheduleError {
    fn from(error: sqlx::Error) -> Self {
        ScheduleError::Internal(error.to_string())
    }
}

impl From<anyhow::Error> for ScheduleError {
    fn from(error: anyhow::Error) -> Self {
        ScheduleError::Internal(format!("{error:#}"))
    }
}

/// The errors in words, with rules numbered from 1.
fn describe(problems: &[Problem]) -> String {
    let texts: Vec<_> = problems
        .iter()
        .map(|Problem { rule, kind }| {
            let reason = match kind {
                ProblemKind::Invalid { reason } => reason.clone(),
                ProblemKind::NoDays => "it has no days".into(),
                ProblemKind::LastBeforeFirst => "its last date is before the first one".into(),
                ProblemKind::TooShort {
                    length_minutes,
                    ranges_minutes,
                } => format!(
                    "its {length_minutes} minutes have to be more than its random ranges \
                     together, {ranges_minutes} minutes"
                ),
                ProblemKind::NoSuchPlaylist => "there is no such playlist".into(),
                ProblemKind::NotInstalled => "its animation isn't installed".into(),
                ProblemKind::Meets { other, time } => format!(
                    "it meets rule {} at {time} with another random range",
                    other + 1
                ),
            };
            format!("rule {}: {reason}", rule + 1)
        })
        .collect();
    texts.join("; ")
}

/// What rules can play.
pub struct Available {
    pub playlists: HashSet<u64>,
    pub animations: HashSet<String>,
}

impl Available {
    fn problems(&self, rules: &[Rule]) -> impl Iterator<Item = Problem> {
        rules.iter().enumerate().filter_map(|(rule, r)| {
            let kind = match &r.plays {
                Scheduled::Playlist { playlist_id } => {
                    (!self.playlists.contains(playlist_id)).then_some(ProblemKind::NoSuchPlaylist)
                }
                Scheduled::Animation { animation_id } => {
                    (!self.animations.contains(animation_id)).then_some(ProblemKind::NotInstalled)
                }
            };
            kind.map(|kind| Problem { rule, kind })
        })
    }
}

/// The schedule at some time.
pub struct Current {
    pub followed: bool,
    revision: u64,
    list: Vec<Rule>,
    pub rules: Rules,
}

impl Current {
    /// Whether the schedule decides what plays. Without any enabled rule, nothing is scheduled, and the
    /// lights are left alone.
    pub fn is_active(&self) -> bool {
        self.followed && self.rules.any_enabled()
    }
}

pub struct Logic {
    storage: Storage,
    zone: Tz,
    seed: u64,
    clock: SharedClock,
    /// Changed only while the controller is locked.
    current: Mutex<Arc<Current>>,
}

impl Logic {
    pub async fn load(
        conn: SharedDbConnection,
        zone: Tz,
        clock: SharedClock,
    ) -> anyhow::Result<Self> {
        let storage = Storage::new(conn);
        let stored = storage.fetch().await?;
        let (rules, _) = Rules::new(&stored.rules, zone, stored.seed, today(&clock, zone));
        Ok(Self {
            storage,
            zone,
            seed: stored.seed,
            clock,
            current: Mutex::new(Arc::new(Current {
                followed: stored.followed,
                revision: stored.revision,
                list: stored.rules,
                rules,
            })),
        })
    }

    pub fn current(&self) -> Arc<Current> {
        self.current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn set_current(&self, current: Current) {
        *self
            .current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::new(current);
    }

    pub fn get(&self) -> Schedule {
        let current = self.current();
        Schedule {
            revision: current.revision,
            followed: current.followed,
            time_zone: self.zone.name().into(),
            rules: current.list.clone(),
        }
    }

    /// Whether a rule plays this playlist, enabled or not.
    pub fn uses_playlist(&self, id: u64) -> bool {
        let playlist = Scheduled::Playlist { playlist_id: id };
        self.current().list.iter().any(|r| r.plays == playlist)
    }

    /// The caller has the controller locked, and tells the program about the change.
    pub async fn replace(
        &self,
        request: ReplaceScheduleRequest,
        available: &Available,
    ) -> Result<(), ScheduleError> {
        let ReplaceScheduleRequest { revision, rules } = request;
        if rules.len() > MAX_RULES {
            return Err(ScheduleError::TooManyRules);
        }
        let (parsed, mut problems) = self.parse(&rules, available);
        problems.retain(|problem| problem.kind.is_error());
        if !problems.is_empty() {
            return Err(ScheduleError::Invalid(problems));
        }
        let revision = self.storage.replace(revision, &rules).await?;
        self.set_current(Current {
            followed: self.current().followed,
            revision,
            list: rules,
            rules: parsed,
        });
        Ok(())
    }

    /// As [`Self::replace`].
    pub async fn set_followed(&self, followed: bool) -> Result<(), ScheduleError> {
        self.storage.set_followed(followed).await?;
        let current = self.current();
        self.set_current(Current {
            followed,
            revision: current.revision,
            list: current.list.clone(),
            rules: current.rules.clone(),
        });
        Ok(())
    }

    fn parse(&self, rules: &[Rule], available: &Available) -> (Rules, Vec<Problem>) {
        let today = today(&self.clock, self.zone);
        let (parsed, mut problems) = Rules::new(rules, self.zone, self.seed, today);
        problems.extend(available.problems(rules));
        problems.sort_by_key(|problem| problem.rule);
        (parsed, problems)
    }

    pub fn preview(
        &self,
        request: PreviewScheduleRequest,
        available: &Available,
    ) -> Result<SchedulePreview, ScheduleError> {
        let days = request.days.unwrap_or(DEFAULT_PREVIEW_DAYS);
        if days > MAX_PREVIEW_DAYS {
            return Err(ScheduleError::TooManyDays);
        }
        let list = request.rules.unwrap_or_else(|| self.current().list.clone());
        if list.len() > MAX_RULES {
            return Err(ScheduleError::TooManyRules);
        }
        let (rules, problems) = self.parse(&list, available);
        let now = self.clock.now();
        Ok(SchedulePreview {
            now: rules.format(now),
            windows: rules.windows(now, days),
            next: (0..list.len())
                .map(|rule| rules.next_window(rule, now))
                .collect(),
            problems,
        })
    }
}

fn today(clock: &SharedClock, zone: Tz) -> chrono::NaiveDate {
    let now: DateTime<Utc> = clock.now();
    now.with_timezone(&zone).date_naive()
}
