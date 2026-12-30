//! What the schedule means: which rule applies at a time, and when that changes. No I/O.

use std::{collections::BTreeSet, ops::Range};

use chrono::{
    DateTime, Datelike, Days, Duration, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone,
    Utc,
};
use chrono_tz::Tz;
use webapi_model::schedule::{
    MAX_RANGE_MINUTES, Moment, Problem, ProblemKind, Repeats, Rule, Scheduled, Weekday, Window,
};

use crate::random::mix;

/// How far ahead the next change is looked for.
const HORIZON_DAYS: u64 = 400;

/// A window of the day before yesterday may still go on: one of 24 hours whose end is late.
const DAYS_BACK: u64 = 2;

const TIME_FORMAT: &str = "%H:%M";
const LOCAL_FORMAT: &str = "%Y-%m-%dT%H:%M";

#[derive(Debug, Clone, PartialEq)]
enum On {
    Weekly {
        /// By their number from Monday.
        days: BTreeSet<u32>,
        between: Option<(NaiveDate, NaiveDate)>,
    },
    Dates {
        first: NaiveDate,
        last: NaiveDate,
        keep_weekly: bool,
    },
}

/// A rule without errors.
#[derive(Debug, Clone, PartialEq)]
struct Parsed {
    enabled: bool,
    plays: Scheduled,
    start: NaiveTime,
    start_range: u32,
    end: NaiveTime,
    end_range: u32,
    on: On,
}

fn parse_time(moment: &Moment) -> Result<NaiveTime, ProblemKind> {
    if moment.range_minutes > MAX_RANGE_MINUTES {
        return Err(ProblemKind::Invalid {
            reason: format!("a random range is over {MAX_RANGE_MINUTES} minutes"),
        });
    }
    NaiveTime::parse_from_str(&moment.time, TIME_FORMAT).map_err(|_| ProblemKind::Invalid {
        reason: format!("{:?} is not a time such as 16:30", moment.time),
    })
}

fn parse_date(date: &str) -> Result<NaiveDate, ProblemKind> {
    date.parse()
        .ok()
        // Far from the limits of the calendar, which arithmetic must not reach.
        .filter(|date: &NaiveDate| (1970..=9999).contains(&date.year()))
        .ok_or_else(|| ProblemKind::Invalid {
            reason: format!("{date:?} is not a date such as 2027-01-02"),
        })
}

fn parse_dates(first: &str, last: &str) -> Result<(NaiveDate, NaiveDate), ProblemKind> {
    let (first, last) = (parse_date(first)?, parse_date(last)?);
    if last < first {
        return Err(ProblemKind::LastBeforeFirst);
    }
    Ok((first, last))
}

fn parse(rule: &Rule) -> Result<Parsed, ProblemKind> {
    let (start, end) = (parse_time(&rule.start)?, parse_time(&rule.end)?);
    let days = match &rule.repeats {
        Repeats::Weekly { days, between } => {
            if days.is_empty() {
                return Err(ProblemKind::NoDays);
            }
            let number = |day: &Weekday| Weekday::ALL.iter().take_while(|d| *d != day).count();
            On::Weekly {
                days: days.iter().map(|day| number(day) as u32).collect(),
                between: between
                    .as_ref()
                    .map(|b| parse_dates(&b.first, &b.last))
                    .transpose()?,
            }
        }
        Repeats::Dates {
            first,
            last,
            keep_weekly,
        } => {
            let (first, last) = parse_dates(first, last)?;
            On::Dates {
                first,
                last,
                keep_weekly: *keep_weekly,
            }
        }
    };
    let mut length = (end - start).num_minutes();
    if length <= 0 {
        length += 24 * 60;
    }
    let ranges = rule.start.range_minutes + rule.end.range_minutes;
    if length <= i64::from(ranges) {
        return Err(ProblemKind::TooShort {
            length_minutes: length as u32,
            ranges_minutes: ranges,
        });
    }
    Ok(Parsed {
        enabled: rule.enabled,
        plays: rule.plays.clone(),
        start,
        start_range: rule.start.range_minutes,
        end,
        end_range: rule.end.range_minutes,
        on: days,
    })
}

impl Parsed {
    fn covers(&self, date: NaiveDate) -> bool {
        match &self.on {
            On::Weekly { days, between } => {
                days.contains(&date.weekday().num_days_from_monday())
                    && between.is_none_or(|(first, last)| (first..=last).contains(&date))
            }
            On::Dates { first, last, .. } => (*first..=*last).contains(&date),
        }
    }

    /// Whether the weekly rules don't apply on this date because of this one.
    fn replaces_weekly(&self, date: NaiveDate) -> bool {
        self.enabled
            && self.covers(date)
            && matches!(
                self.on,
                On::Dates {
                    keep_weekly: false,
                    ..
                }
            )
    }

    /// The first date worth looking at.
    fn first_date(&self) -> Option<NaiveDate> {
        match &self.on {
            On::Weekly { between, .. } => between.map(|(first, _)| first),
            On::Dates { first, .. } => Some(*first),
        }
    }

    /// Start and end on this date, before drawing the random times.
    fn nominal(&self, date: NaiveDate) -> (NaiveDateTime, NaiveDateTime) {
        let end_date = if self.end <= self.start {
            date + Days::new(1)
        } else {
            date
        };
        (date.and_time(self.start), end_date.and_time(self.end))
    }
}

/// The rules of a schedule which have no errors, in a time zone, with the seed of the random times.
#[derive(Debug, Clone)]
pub struct Rules {
    /// `None` in the place of a rule with an error.
    rules: Vec<Option<Parsed>>,
    zone: Tz,
    seed: u64,
}

pub fn format_local(time: DateTime<Utc>, zone: Tz) -> String {
    time.with_timezone(&zone).format(LOCAL_FORMAT).to_string()
}

/// The moment of a local time. One which doesn't exist becomes the first one after it which does; of
/// one which happens twice, this is the first.
fn resolve(zone: Tz, local: NaiveDateTime) -> DateTime<Utc> {
    // Even where a time zone skipped a whole day.
    for minutes in 0..=2 * 24 * 60 {
        match zone.from_local_datetime(&(local + Duration::minutes(minutes))) {
            LocalResult::Single(time) | LocalResult::Ambiguous(time, _) => return time.to_utc(),
            LocalResult::None => {}
        }
    }
    local.and_utc()
}

impl Rules {
    /// The rules without errors, and what is wrong with the others or worth a warning.
    pub fn new(rules: &[Rule], zone: Tz, seed: u64, today: NaiveDate) -> (Self, Vec<Problem>) {
        let mut problems = vec![];
        let parsed = rules.iter().enumerate().map(|(rule, r)| {
            parse(r)
                .map_err(|kind| problems.push(Problem { rule, kind }))
                .ok()
        });
        let rules = Self {
            rules: parsed.collect(),
            zone,
            seed,
        };
        for a in 0..rules.rules.len() {
            for b in a + 1..rules.rules.len() {
                if let Some(time) = rules.meeting(a, b, today) {
                    for (rule, other) in [(a, b), (b, a)] {
                        let time = time.format(TIME_FORMAT).to_string();
                        let kind = ProblemKind::Meets { other, time };
                        problems.push(Problem { rule, kind });
                    }
                }
            }
        }
        problems.sort_by_key(|problem| problem.rule);
        (rules, problems)
    }

    pub fn local_date(&self, time: DateTime<Utc>) -> NaiveDate {
        time.with_timezone(&self.zone).date_naive()
    }

    pub fn format(&self, time: DateTime<Utc>) -> String {
        format_local(time, self.zone)
    }

    fn rule(&self, index: usize) -> Option<&Parsed> {
        self.rules.get(index)?.as_ref()
    }

    /// Whether the rule starts on this date, if it is enabled.
    fn applies(&self, index: usize, date: NaiveDate) -> bool {
        let Some(rule) = self.rule(index).filter(|rule| rule.covers(date)) else {
            return false;
        };
        let weekly = matches!(rule.on, On::Weekly { .. });
        !weekly || !self.rules.iter().flatten().any(|r| r.replaces_weekly(date))
    }

    /// The real time of a moment. The random part depends on the moment only, not on the rule: rules
    /// which meet stay joined, and editing or restarting doesn't draw another one.
    fn draw(&self, nominal: NaiveDateTime, range: u32) -> DateTime<Utc> {
        let minute = nominal.and_utc().timestamp().div_euclid(60);
        let random = mix(self.seed ^ mix(minute as u64));
        let range = i64::from(range);
        let offset = (random % (2 * range + 1) as u64) as i64 - range;
        resolve(self.zone, nominal) + Duration::minutes(offset)
    }

    /// When the rule plays if it starts on this date. Nobody looks whether it is enabled.
    fn window(&self, index: usize, date: NaiveDate) -> Option<Range<DateTime<Utc>>> {
        if !self.applies(index, date) {
            return None;
        }
        let rule = self.rule(index)?;
        let (start, end) = rule.nominal(date);
        let window = self.draw(start, rule.start_range)..self.draw(end, rule.end_range);
        // It may be empty when the clocks change.
        (!window.is_empty()).then_some(window)
    }

    fn enabled(&self) -> impl Iterator<Item = usize> {
        (0..self.rules.len()).filter(|&i| self.rule(i).is_some_and(|rule| rule.enabled))
    }

    /// The rule which applies: the first one with a window around this time.
    pub fn at(&self, time: DateTime<Utc>) -> Option<usize> {
        let today = self.local_date(time);
        let dates = || {
            (today - Days::new(DAYS_BACK))
                .iter_days()
                .take(DAYS_BACK as usize + 2)
        };
        self.enabled().find(|&rule| {
            dates().any(|date| self.window(rule, date).is_some_and(|w| w.contains(&time)))
        })
    }

    /// What is due at this time.
    pub fn due(&self, time: DateTime<Utc>) -> Option<&Scheduled> {
        self.at(time).and_then(|rule| self.plays(rule))
    }

    pub fn any_enabled(&self) -> bool {
        self.enabled().next().is_some()
    }

    pub fn plays(&self, index: usize) -> Option<&Scheduled> {
        self.rule(index).map(|rule| &rule.plays)
    }

    /// The starts and ends of the windows which start on the dates given.
    fn boundaries(&self, dates: impl Iterator<Item = NaiveDate>) -> BTreeSet<DateTime<Utc>> {
        dates
            .flat_map(|date| {
                self.enabled()
                    .filter_map(move |rule| self.window(rule, date))
                    .flat_map(|window| [window.start, window.end])
            })
            .collect()
    }

    /// When something else is due than at this time, and what. `None` if that takes over a year.
    pub fn next_change(&self, time: DateTime<Utc>) -> Option<(DateTime<Utc>, Option<&Scheduled>)> {
        let now = self.due(time);
        let first = self.local_date(time) - Days::new(DAYS_BACK);
        // A window may be drawn up to an hour before its date, or end two days after it.
        let mut from = time;
        for days in (0..HORIZON_DAYS).step_by(4) {
            let start = first + Days::new(days);
            // All boundaries before this are among those of the dates looked at.
            let until = resolve(
                self.zone,
                (start + Days::new(DAYS_BACK + 4)).and_time(NaiveTime::MIN),
            ) - Duration::hours(1);
            let dates = start.iter_days().take(DAYS_BACK as usize + 4);
            let changed = self
                .boundaries(dates)
                .into_iter()
                .filter(|&boundary| boundary > from && boundary < until)
                .map(|boundary| (boundary, self.due(boundary)))
                .find(|(_, due)| *due != now);
            if changed.is_some() {
                return changed;
            }
            from = from.max(until - Duration::milliseconds(1));
        }
        None
    }

    /// What plays when, from the start of today.
    pub fn windows(&self, now: DateTime<Utc>, days: u32) -> Vec<Window> {
        let today = self.local_date(now);
        let days = u64::from(days);
        let midnight = |days: u64| {
            let date = today + Days::new(days);
            resolve(self.zone, date.and_time(NaiveTime::MIN))
        };
        let (from, until) = (midnight(0), midnight(days));
        let dates = (today - Days::new(DAYS_BACK))
            .iter_days()
            .take((DAYS_BACK + days) as usize + 1);
        let mut times = self.boundaries(dates);
        times.retain(|&time| time > from && time < until);
        times.extend([from, until]);

        let times: Vec<_> = times.into_iter().collect();
        let mut windows: Vec<(usize, Range<DateTime<Utc>>)> = vec![];
        for pair in times.windows(2) {
            let Some(rule) = self.at(pair[0]) else {
                continue;
            };
            match windows.last_mut() {
                Some((last, window))
                    if window.end == pair[0] && self.plays(*last) == self.plays(rule) =>
                {
                    window.end = pair[1];
                }
                _ => windows.push((rule, pair[0]..pair[1])),
            }
        }
        windows
            .into_iter()
            .map(|(rule, window)| self.describe(rule, window))
            .collect()
    }

    fn describe(&self, rule: usize, window: Range<DateTime<Utc>>) -> Window {
        Window {
            rule,
            start: self.format(window.start),
            end: self.format(window.end),
        }
    }

    /// The window of a rule which goes on or comes next, whatever the other rules do except replacing
    /// it.
    pub fn next_window(&self, index: usize, now: DateTime<Utc>) -> Option<Window> {
        let mut first = self.local_date(now) - Days::new(DAYS_BACK);
        if let Some(date) = self.rule(index)?.first_date() {
            first = first.max(date);
        }
        first
            .iter_days()
            .take(HORIZON_DAYS as usize)
            .filter_map(|date| self.window(index, date))
            .find(|window| window.end > now)
            .map(|window| self.describe(index, window))
    }

    /// The time at which one of the rules ends and the other one starts, with different ranges.
    fn meeting(&self, a: usize, b: usize, today: NaiveDate) -> Option<NaiveTime> {
        let (first, second) = (self.rule(a)?, self.rule(b)?);
        if !first.enabled || !second.enabled {
            return None;
        }
        // From the first date on which both can apply, everything repeats after a week.
        let from = [first.first_date(), second.first_date()]
            .into_iter()
            .flatten()
            .fold(today, NaiveDate::max);
        let dates = || (from - Days::new(1)).iter_days().take(10);
        let ends_as_starts = |x: usize, y: usize| {
            let (one, other) = (self.rule(x)?, self.rule(y)?);
            if one.end != other.start || one.end_range == other.start_range {
                return None;
            }
            let ends: BTreeSet<_> = dates()
                .filter(|&date| self.applies(x, date))
                .map(|date| one.nominal(date).1)
                .collect();
            dates()
                .filter(|&date| self.applies(y, date))
                .any(|date| ends.contains(&other.nominal(date).0))
                .then_some(one.end)
        };
        ends_as_starts(a, b).or_else(|| ends_as_starts(b, a))
    }
}
