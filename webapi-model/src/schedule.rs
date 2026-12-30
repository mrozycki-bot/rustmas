//! The schedule: at which times the backend plays what by itself.
//!
//! Dates are strings such as `2027-01-02`, times `16:30` and moments `2027-01-02T16:30`, all in the
//! time zone of the backend: clients show them as they are, whatever their own time zone is.

use serde::{Deserialize, Serialize};

/// The largest random range, to either side.
pub const MAX_RANGE_MINUTES: u32 = 60;

/// How many days a preview shows unless the request says otherwise.
pub const DEFAULT_PREVIEW_DAYS: u32 = 7;

pub const MAX_PREVIEW_DAYS: u32 = 31;

/// What a rule plays.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Scheduled {
    Playlist {
        playlist_id: u64,
    },
    /// One animation, with its saved values.
    Animation {
        animation_id: String,
    },
}

/// When a rule starts or ends.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Moment {
    /// `16:30`
    pub time: String,
    /// The real time is up to this much earlier or later, another one every day.
    #[serde(default)]
    pub range_minutes: u32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    pub const ALL: [Weekday; 7] = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ];
}

/// Two dates and what is between them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DateRange {
    pub first: String,
    pub last: String,
}

/// On which days a rule starts.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Repeats {
    Weekly {
        days: Vec<Weekday>,
        /// Only between these dates.
        #[serde(default)]
        between: Option<DateRange>,
    },
    /// On every date from the first to the last one. This replaces the weekly rules on these dates,
    /// unless `keep_weekly`.
    Dates {
        first: String,
        last: String,
        #[serde(default)]
        keep_weekly: bool,
    },
}

/// A time at which something plays.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub enabled: bool,
    pub plays: Scheduled,
    pub start: Moment,
    /// On the next day, if it isn't after the start.
    pub end: Moment,
    pub repeats: Repeats,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Schedule {
    /// Grows with every change of the rules.
    pub revision: u64,
    /// Otherwise the rules do nothing.
    pub followed: bool,
    /// The time zone of the backend, such as `Europe/Warsaw`.
    pub time_zone: String,
    /// Where several apply at once, the first one of them wins.
    pub rules: Vec<Rule>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ReplaceScheduleRequest {
    /// The revision which the client has changed. If there is a newer one, the request is refused
    /// with 412.
    pub revision: u64,
    pub rules: Vec<Rule>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FollowScheduleRequest {
    pub followed: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct PreviewScheduleRequest {
    /// The stored ones if there are none.
    #[serde(default)]
    pub rules: Option<Vec<Rule>>,
    /// [`DEFAULT_PREVIEW_DAYS`] if there are none.
    #[serde(default)]
    pub days: Option<u32>,
}

/// Something wrong with a rule.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The index of the rule.
    pub rule: usize,
    #[serde(flatten)]
    pub kind: ProblemKind,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "problem", rename_all = "snake_case")]
pub enum ProblemKind {
    /// A date or time can't be read, or a range is too large.
    Invalid {
        reason: String,
    },
    NoDays,
    LastBeforeFirst,
    /// It isn't longer than its two random ranges together, so it could end before it starts.
    TooShort {
        length_minutes: u32,
        ranges_minutes: u32,
    },
    NoSuchPlaylist,
    /// A warning: nothing plays at that time until the animation is installed again.
    NotInstalled,
    /// A warning: another rule starts when this one ends, or the other way round, but with another
    /// random range, so there may be a gap or an overlap.
    Meets {
        other: usize,
        time: String,
    },
}

impl ProblemKind {
    /// Whether the rule can't be stored.
    pub fn is_error(&self) -> bool {
        !matches!(self, Self::NotInstalled | Self::Meets { .. })
    }
}

/// When a rule plays, with the random times.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Window {
    /// The index of the rule.
    pub rule: usize,
    pub start: String,
    pub end: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SchedulePreview {
    /// The time of the backend.
    pub now: String,
    /// What plays when, from the start of today: they don't overlap, and are cut at the end of the
    /// last day. Without rules which have errors.
    pub windows: Vec<Window>,
    /// The next time of each rule, or the one going on, as if it was enabled and no higher rule was in
    /// its way. `None` if it has errors or its dates have passed.
    pub next: Vec<Option<Window>>,
    pub problems: Vec<Problem>,
}

/// When the schedule starts something else.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct NextChange {
    /// In seconds since 1970.
    pub timestamp: i64,
    pub at: String,
    /// `None` if the lights turn off.
    pub plays: Option<Scheduled>,
}
