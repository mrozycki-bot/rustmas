//! The schedule in words.

use rustmas_webapi_client::schedule::{
    Moment, Problem, ProblemKind, Repeats, Rule, Scheduled, Weekday,
};

use super::dates;
use crate::{i18n::Translator, state::AppState, transport::duration};

const PLAYLIST_COLORS: [&str; 6] = [
    "#ffcb00", "#ff9ecb", "#8fe3c0", "#c9b6ff", "#ffab73", "#d6e36b",
];
const ANIMATION_COLOR: &str = "#9cc4ff";

/// What can be scheduled, with the names as shown.
#[derive(Clone, PartialEq)]
pub struct Names {
    pub playlists: Vec<(u64, String)>,
    pub animations: Vec<(String, String)>,
}

impl Names {
    pub fn new(state: &AppState) -> Self {
        let playlists = state.playlists.iter().flatten();
        let animations = state.translated_animations().unwrap_or_default();
        Self {
            playlists: playlists.map(|p| (p.id, p.name.clone())).collect(),
            animations: animations.into_iter().map(|a| (a.id, a.name)).collect(),
        }
    }

    pub fn name(&self, plays: &Scheduled) -> String {
        match plays {
            Scheduled::Playlist { playlist_id } => self
                .playlists
                .iter()
                .find(|(id, _)| id == playlist_id)
                .map(|(_, name)| name.clone())
                // Not loaded yet.
                .unwrap_or_else(|| "…".into()),
            Scheduled::Animation { animation_id } => self
                .animations
                .iter()
                .find(|(id, _)| id == animation_id)
                .map_or_else(|| animation_id.clone(), |(_, name)| name.clone()),
        }
    }

    /// The animation isn't installed.
    pub fn missing(&self, plays: &Scheduled) -> bool {
        match plays {
            Scheduled::Playlist { .. } => false,
            Scheduled::Animation { animation_id } => {
                !self.animations.is_empty()
                    && !self.animations.iter().any(|(id, _)| id == animation_id)
            }
        }
    }

    /// The style of what stands for it.
    pub fn color(&self, plays: &Scheduled) -> String {
        let color = match plays {
            Scheduled::Playlist { playlist_id } => {
                let place = self.playlists.iter().position(|(id, _)| id == playlist_id);
                PLAYLIST_COLORS[place.unwrap_or(0) % PLAYLIST_COLORS.len()]
            }
            Scheduled::Animation { .. } => ANIMATION_COLOR,
        };
        format!("background: {color};")
    }

    /// What a new rule plays until something else is chosen.
    pub fn first(&self) -> Option<Scheduled> {
        let playlist = self
            .playlists
            .first()
            .map(|(id, _)| Scheduled::Playlist { playlist_id: *id });
        playlist.or_else(|| {
            self.animations.first().map(|(id, _)| Scheduled::Animation {
                animation_id: id.clone(),
            })
        })
    }
}

/// `16:00 to 23:00`
pub fn range(t: &Translator, from: &str, to: &str) -> String {
    let args = [
        ("from", from.to_owned().into()),
        ("to", to.to_owned().into()),
    ];
    t.t_args("schedule-range", &args)
}

fn moment(moment: &Moment) -> String {
    match moment.range_minutes {
        0 => moment.time.clone(),
        range => format!("{} ±{range} min", moment.time),
    }
}

fn days(t: &Translator, days: &[Weekday]) -> String {
    let has = |day: &Weekday| days.contains(day);
    let (week, weekend) = Weekday::ALL.split_at(5);
    let (all_week, all_weekend) = (week.iter().all(has), weekend.iter().all(has));
    match (all_week, all_weekend) {
        (true, true) => t.t("schedule-every-day"),
        (true, false) if !weekend.iter().any(has) => t.t("schedule-weekdays"),
        (false, true) if !week.iter().any(has) => t.t("schedule-weekends"),
        _ => Weekday::ALL
            .iter()
            .zip(dates::weekdays(t))
            .filter(|(day, _)| has(day))
            .map(|(_, name)| name)
            .collect::<Vec<_>>()
            .join(", "),
    }
}

fn date_range(t: &Translator, first: &str, last: &str) -> String {
    let short = |date: &str| dates::day(date).map_or_else(String::new, |d| dates::short(t, d));
    if first == last {
        short(first)
    } else {
        range(t, &short(first), &short(last))
    }
}

/// `Weekends, 15:00 ±30 min to 23:30 ±15 min`
pub fn rule(t: &Translator, rule: &Rule) -> String {
    let times = range(t, &moment(&rule.start), &moment(&rule.end));
    match &rule.repeats {
        Repeats::Weekly { days, between } => {
            let days = self::days(t, days);
            match between {
                Some(between) => {
                    let between = date_range(t, &between.first, &between.last);
                    format!("{days}, {between}, {times}")
                }
                None => format!("{days}, {times}"),
            }
        }
        Repeats::Dates {
            first,
            last,
            keep_weekly,
        } => {
            let weekly = if *keep_weekly {
                "schedule-with-weekly"
            } else {
                "schedule-without-weekly"
            };
            format!("{}, {times}, {}", date_range(t, first, last), t.t(weekly))
        }
    }
}

/// What is wrong with a rule. `rules` are the ones the problem is about.
pub fn problem(t: &Translator, problem: &Problem, rules: &[Rule], names: &Names) -> String {
    let length = |minutes: u32| duration(t, minutes * 60);
    match &problem.kind {
        ProblemKind::Invalid { .. } => t.t("schedule-invalid"),
        ProblemKind::NoDays => t.t("schedule-no-days"),
        ProblemKind::LastBeforeFirst => t.t("schedule-last-before-first"),
        ProblemKind::TooShort {
            length_minutes,
            ranges_minutes,
        } => t.t_args(
            "schedule-too-short",
            &[
                ("length", length(*length_minutes).into()),
                ("ranges", length(*ranges_minutes).into()),
            ],
        ),
        ProblemKind::NoSuchPlaylist => t.t("schedule-no-playlist"),
        ProblemKind::NotInstalled => t.t("schedule-not-installed"),
        ProblemKind::Meets { other, time } => {
            let name = rules.get(*other).map(|rule| names.name(&rule.plays));
            t.t_args(
                "schedule-meets",
                &[
                    ("name", name.unwrap_or_default().into()),
                    ("time", time.clone().into()),
                ],
            )
        }
    }
}
