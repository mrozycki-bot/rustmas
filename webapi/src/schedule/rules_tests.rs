use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::{Europe::Warsaw, Tz};
use webapi_model::schedule::{
    DateRange, Moment, ProblemKind, Repeats, Rule, Scheduled, Weekday, Window,
};

use super::rules::Rules;

const SEED: u64 = 42;

fn playlist(playlist_id: u64) -> Scheduled {
    Scheduled::Playlist { playlist_id }
}

fn moment(time: &str) -> Moment {
    // `16:30` or `16:30~15`
    let (time, range) = time.split_once('~').unwrap_or((time, "0"));
    Moment {
        time: time.into(),
        range_minutes: range.parse().unwrap(),
    }
}

fn rule(plays: u64, start: &str, end: &str, repeats: Repeats) -> Rule {
    Rule {
        enabled: true,
        plays: playlist(plays),
        start: moment(start),
        end: moment(end),
        repeats,
    }
}

fn on(days: &[Weekday]) -> Repeats {
    Repeats::Weekly {
        days: days.to_vec(),
        between: None,
    }
}

fn daily() -> Repeats {
    on(&Weekday::ALL)
}

fn dates(first: &str, last: &str) -> Repeats {
    Repeats::Dates {
        first: first.into(),
        last: last.into(),
        keep_weekly: false,
    }
}

fn also_on(first: &str, last: &str) -> Repeats {
    Repeats::Dates {
        first: first.into(),
        last: last.into(),
        keep_weekly: true,
    }
}

fn local(time: &str) -> DateTime<Utc> {
    let time = NaiveDateTime::parse_from_str(time, "%Y-%m-%d %H:%M").unwrap();
    Warsaw
        .from_local_datetime(&time)
        .earliest()
        .unwrap()
        .to_utc()
}

fn date(date: &str) -> NaiveDate {
    date.parse().unwrap()
}

fn with_seed(rules: &[Rule], seed: u64) -> Rules {
    let (parsed, problems) = Rules::new(rules, Warsaw, seed, date("2026-12-30"));
    assert!(problems.iter().all(|p| !p.kind.is_error()), "{problems:?}");
    parsed
}

fn rules(rules: &[Rule]) -> Rules {
    with_seed(rules, SEED)
}

fn problems(rules: &[Rule]) -> Vec<(usize, ProblemKind)> {
    let (_, problems) = Rules::new(rules, Warsaw, SEED, date("2026-12-30"));
    problems.into_iter().map(|p| (p.rule, p.kind)).collect()
}

#[track_caller]
fn expect_due(rules: &Rules, time: &str, expected: impl Into<Option<u64>>) {
    assert_eq!(
        rules.due(local(time)),
        expected.into().map(playlist).as_ref(),
        "at {time}"
    );
}

/// The next change after a time: when, and what plays.
fn next(rules: &Rules, time: &str) -> Option<(String, Option<Scheduled>)> {
    let (at, plays) = rules.next_change(local(time))?;
    Some((rules.format(at), plays.cloned()))
}

fn at(time: &str, plays: impl Into<Option<u64>>) -> Option<(String, Option<Scheduled>)> {
    Some((time.replace(' ', "T"), plays.into().map(playlist)))
}

/// The windows of some days from a time, as `rule start end`.
fn windows(rules: &Rules, time: &str, days: u32) -> Vec<String> {
    let text = |w: Window| format!("{} {} {}", w.rule, w.start, w.end);
    rules
        .windows(local(time), days)
        .into_iter()
        .map(text)
        .collect()
}

#[test]
fn a_window_includes_its_start_but_not_its_end() {
    let rules = rules(&[rule(1, "16:00", "22:00", daily())]);

    expect_due(&rules, "2026-12-30 15:59", None);
    expect_due(&rules, "2026-12-30 16:00", 1);
    expect_due(&rules, "2026-12-30 21:59", 1);
    expect_due(&rules, "2026-12-30 22:00", None);
    assert_eq!(next(&rules, "2026-12-30 12:00"), at("2026-12-30 16:00", 1));
    assert_eq!(
        next(&rules, "2026-12-30 16:00"),
        at("2026-12-30 22:00", None)
    );
    assert_eq!(next(&rules, "2026-12-30 22:00"), at("2026-12-31 16:00", 1));
}

#[test]
fn nothing_is_due_without_enabled_rules() {
    let mut off = rule(1, "16:00", "22:00", daily());
    off.enabled = false;

    for rules in [rules(&[]), rules(&[off])] {
        expect_due(&rules, "2026-12-30 18:00", None);
        assert_eq!(next(&rules, "2026-12-30 18:00"), None);
        assert!(windows(&rules, "2026-12-30 18:00", 7).is_empty());
    }
}

#[test]
fn a_window_over_midnight_belongs_to_the_day_it_starts_on() {
    // Friday 1 January 2027.
    let rules = rules(&[rule(1, "18:00", "02:00", on(&[Weekday::Friday]))]);

    expect_due(&rules, "2027-01-01 01:00", None);
    expect_due(&rules, "2027-01-01 23:59", 1);
    expect_due(&rules, "2027-01-02 00:00", 1);
    expect_due(&rules, "2027-01-02 01:59", 1);
    expect_due(&rules, "2027-01-02 02:00", None);
    expect_due(&rules, "2027-01-02 18:00", None);
    assert_eq!(
        next(&rules, "2027-01-01 20:00"),
        at("2027-01-02 02:00", None)
    );
}

#[test]
fn an_end_at_the_start_is_a_day_later() {
    let rules = rules(&[rule(1, "18:00", "18:00", on(&[Weekday::Friday]))]);

    expect_due(&rules, "2027-01-01 17:59", None);
    expect_due(&rules, "2027-01-01 18:00", 1);
    expect_due(&rules, "2027-01-02 17:59", 1);
    expect_due(&rules, "2027-01-02 18:00", None);
}

#[test]
fn a_window_which_ends_at_midnight() {
    let rules = rules(&[rule(1, "20:00", "00:00", daily())]);

    expect_due(&rules, "2026-12-30 23:59", 1);
    expect_due(&rules, "2026-12-31 00:00", None);
    assert_eq!(
        windows(&rules, "2026-12-30 12:00", 1),
        ["0 2026-12-30T20:00 2026-12-31T00:00"]
    );
}

#[test]
fn weekly_rules_can_apply_between_dates_only() {
    let rules = rules(&[rule(
        1,
        "16:00",
        "22:00",
        Repeats::Weekly {
            days: vec![Weekday::Monday, Weekday::Saturday],
            between: Some(DateRange {
                first: "2027-01-02".into(),
                last: "2027-01-04".into(),
            }),
        },
    )]);

    // Monday, Saturday, Sunday, Monday, Saturday.
    expect_due(&rules, "2026-12-28 18:00", None);
    expect_due(&rules, "2027-01-02 18:00", 1);
    expect_due(&rules, "2027-01-03 18:00", None);
    expect_due(&rules, "2027-01-04 18:00", 1);
    expect_due(&rules, "2027-01-09 18:00", None);
    assert_eq!(next(&rules, "2027-01-04 22:00"), None);
}

#[test]
fn the_higher_rule_wins() {
    let rules = rules(&[
        rule(1, "18:00", "19:00", daily()),
        rule(2, "16:00", "22:00", daily()),
    ]);

    expect_due(&rules, "2026-12-30 17:59", 2);
    expect_due(&rules, "2026-12-30 18:30", 1);
    expect_due(&rules, "2026-12-30 19:00", 2);
    assert_eq!(
        windows(&rules, "2026-12-30 12:00", 1),
        [
            "1 2026-12-30T16:00 2026-12-30T18:00",
            "0 2026-12-30T18:00 2026-12-30T19:00",
            "1 2026-12-30T19:00 2026-12-30T22:00",
        ]
    );
}

/// The example discussed with the owner: Calm on one Saturday leaves nothing of the weekend's Evening
/// mix, neither before nor after it.
#[test]
fn a_date_replaces_the_weekly_times_of_its_day() {
    let weekend = on(&[Weekday::Friday, Weekday::Saturday, Weekday::Sunday]);
    let (calm, evening_mix) = (1, 2);
    let rules = rules(&[
        rule(calm, "16:00", "23:00", dates("2027-01-02", "2027-01-02")),
        rule(evening_mix, "15:00", "01:00", weekend),
    ]);

    assert_eq!(
        windows(&rules, "2027-01-01 12:00", 3),
        [
            // Friday's goes on after midnight.
            "1 2027-01-01T15:00 2027-01-02T01:00",
            "0 2027-01-02T16:00 2027-01-02T23:00",
            "1 2027-01-03T15:00 2027-01-04T00:00",
        ]
    );
    expect_due(&rules, "2027-01-02 15:30", None);
    expect_due(&rules, "2027-01-02 23:30", None);
    // It happens once.
    expect_due(&rules, "2027-01-09 15:30", evening_mix);
    expect_due(&rules, "2028-01-02 16:30", evening_mix);
}

#[test]
fn a_date_replaces_weekly_times_wherever_it_is_in_the_list() {
    let rules = rules(&[
        rule(2, "15:00", "23:00", daily()),
        rule(1, "18:00", "20:00", dates("2027-01-02", "2027-01-03")),
    ]);

    expect_due(&rules, "2027-01-02 16:00", None);
    expect_due(&rules, "2027-01-03 19:00", 1);
    expect_due(&rules, "2027-01-04 16:00", 2);
}

#[test]
fn a_date_can_keep_the_weekly_times() {
    let rules = rules(&[
        rule(1, "18:00", "20:00", also_on("2027-01-02", "2027-01-02")),
        rule(2, "15:00", "23:00", daily()),
    ]);

    expect_due(&rules, "2027-01-02 16:00", 2);
    expect_due(&rules, "2027-01-02 19:00", 1);
    expect_due(&rules, "2027-01-02 20:00", 2);
}

#[test]
fn a_date_which_is_off_replaces_nothing() {
    let mut off = rule(1, "18:00", "20:00", dates("2027-01-02", "2027-01-02"));
    off.enabled = false;
    let rules = rules(&[off, rule(2, "15:00", "23:00", daily())]);

    expect_due(&rules, "2027-01-02 19:00", 2);
}

#[test]
fn dates_dont_replace_each_other() {
    let rules = rules(&[
        rule(1, "18:00", "20:00", dates("2027-01-02", "2027-01-02")),
        rule(2, "15:00", "23:00", dates("2027-01-01", "2027-01-03")),
    ]);

    expect_due(&rules, "2027-01-02 16:00", 2);
    expect_due(&rules, "2027-01-02 19:00", 1);
}

#[test]
fn the_next_change_ignores_boundaries_where_the_same_goes_on() {
    let rules = rules(&[
        rule(1, "20:00", "22:00", daily()),
        rule(1, "16:00", "20:00", daily()),
        rule(2, "22:00", "23:00", daily()),
    ]);

    assert_eq!(next(&rules, "2026-12-30 17:00"), at("2026-12-30 22:00", 2));
    assert_eq!(
        windows(&rules, "2026-12-30 12:00", 1),
        [
            "1 2026-12-30T16:00 2026-12-30T22:00",
            "2 2026-12-30T22:00 2026-12-30T23:00",
        ]
    );
}

#[test]
fn the_next_change_is_found_months_ahead() {
    let rules = rules(&[
        rule(1, "00:00", "00:00", daily()),
        rule(2, "16:00", "17:00", dates("2027-06-24", "2027-06-24")),
    ]);

    // The date replaces what would have started on it at midnight.
    assert_eq!(
        next(&rules, "2026-12-30 17:00"),
        at("2027-06-24 00:00", None)
    );
    assert_eq!(next(&rules, "2027-06-24 00:00"), at("2027-06-24 16:00", 2));
}

#[test]
fn always_the_same_never_changes() {
    let rules = rules(&[rule(1, "00:00", "00:00", daily())]);

    assert_eq!(next(&rules, "2026-12-30 17:00"), None);
}

/// Changing how times are drawn would move the times of everyone's schedule.
#[test]
fn random_times_dont_change_between_versions() {
    let rules = rules(&[rule(1, "16:30~15", "23:00~30", daily())]);

    assert_eq!(
        windows(&rules, "2026-12-30 12:00", 4),
        [
            "0 2026-12-30T16:30 2026-12-30T23:00",
            "0 2026-12-31T16:45 2026-12-31T23:22",
            "0 2027-01-01T16:23 2027-01-01T23:20",
            "0 2027-01-02T16:38 2027-01-02T22:54",
        ]
    );
}

#[test]
fn random_times_stay_in_their_range_and_use_all_of_it() {
    let rules = rules(&[rule(1, "16:30~15", "23:00", daily())]);

    let mut minutes: Vec<_> = rules
        .windows(local("2026-01-01 12:00"), 360)
        .into_iter()
        .map(|window| window.start[11..].to_owned())
        .collect();
    assert_eq!(minutes.len(), 360);
    minutes.sort();
    minutes.dedup();
    assert_eq!(minutes.len(), 31, "{minutes:?}");
    assert_eq!(minutes.first().unwrap(), "16:15");
    assert_eq!(minutes.last().unwrap(), "16:45");
}

#[test]
fn random_times_depend_on_the_seed() {
    let list = [rule(1, "16:30~60", "23:00~60", daily())];

    assert_ne!(
        windows(&with_seed(&list, 1), "2026-12-30 12:00", 7),
        windows(&with_seed(&list, 2), "2026-12-30 12:00", 7)
    );
}

#[test]
fn rules_which_meet_with_the_same_range_stay_joined() {
    let rules = rules(&[
        rule(1, "16:00", "20:00~60", daily()),
        rule(2, "20:00~60", "23:00", daily()),
    ]);

    let windows = rules.windows(local("2026-12-30 12:00"), 60);
    assert_eq!(windows.len(), 120);
    for pair in windows.chunks(2) {
        assert_eq!(pair[0].end, pair[1].start);
    }
}

#[test]
fn a_start_may_be_drawn_before_midnight() {
    let rules = rules(&[rule(
        1,
        "00:00~60",
        "12:00",
        dates("2027-01-01", "2027-02-28"),
    )]);

    let mut before = 0;
    let mut day = date("2027-01-02");
    while day <= date("2027-02-28") {
        let start = format!("{} 23:59", day.pred_opt().unwrap());
        let due = rules.due(local(&start)).is_some();
        let (at, plays) = rules.next_change(local(&start)).unwrap();
        // If it hasn't started yet, it does within an hour, otherwise it goes on until noon.
        assert_eq!(plays.is_none(), due);
        let limit = if due { 12 * 60 + 1 } else { 61 };
        assert!((at - local(&start)).num_minutes() <= limit);
        before += u32::from(due);
        day = day.succ_opt().unwrap();
    }
    assert!((10..50).contains(&before), "{before}");
}

/// On 28 March 2027 the clocks go from 02:00 to 03:00.
#[test]
fn a_time_which_doesnt_exist_moves_to_the_first_one_which_does() {
    let rules = rules(&[
        rule(1, "02:30", "05:00", on(&[Weekday::Sunday])),
        rule(2, "22:00", "02:15", on(&[Weekday::Saturday])),
    ]);

    assert_eq!(
        windows(&rules, "2027-03-28 12:00", 1),
        [
            "1 2027-03-28T00:00 2027-03-28T03:00",
            "0 2027-03-28T03:00 2027-03-28T05:00",
        ]
    );
    assert_eq!(next(&rules, "2027-03-28 01:59"), at("2027-03-28 03:00", 1));
}

/// The same moment, whether it is given as 02:30 or 03:00: such a window has no length.
#[test]
fn a_window_which_the_clock_change_swallows_is_left_out() {
    let rules = rules(&[rule(1, "02:10", "02:50", daily())]);

    assert!(windows(&rules, "2027-03-28 12:00", 1).is_empty());
    assert_eq!(next(&rules, "2027-03-28 00:00"), at("2027-03-29 02:10", 1));
}

/// On 31 October 2027 the hour from 02:00 to 03:00 happens twice.
#[test]
fn a_time_which_happens_twice_counts_the_first_time() {
    let list = [rule(1, "01:00", "02:30", daily())];
    let rules = rules(&list);

    let (end, plays) = rules.next_change(local("2027-10-31 01:30")).unwrap();
    assert_eq!(plays, None);
    assert_eq!(
        end,
        "2027-10-31T00:30:00Z".parse::<DateTime<Utc>>().unwrap()
    );
    // The second 02:15.
    let second = "2027-10-31T01:15:00Z".parse().unwrap();
    assert_eq!(rules.format(second), "2027-10-31T02:15");
    assert_eq!(rules.due(second), None);
}

#[test]
fn times_are_those_of_the_time_zone() {
    let list = [rule(1, "16:00", "22:00", daily())];
    let time = "2026-12-30T16:00:00Z".parse().unwrap();

    for (zone, due) in [
        (Tz::UTC, true),
        (Warsaw, true),
        (Tz::America__New_York, false),
    ] {
        let (rules, _) = Rules::new(&list, zone, SEED, date("2026-12-30"));
        assert_eq!(rules.due(time).is_some(), due, "{zone}");
    }
}

#[test]
fn the_next_window_of_a_rule_ignores_higher_rules() {
    let mut off = rule(3, "10:00", "11:00", daily());
    off.enabled = false;
    let rules = rules(&[
        rule(1, "00:00", "00:00", daily()),
        rule(2, "16:00", "22:00", daily()),
        off,
        rule(4, "16:00", "22:00", dates("2026-12-01", "2026-12-24")),
        rule(5, "16:00", "22:00", also_on("2028-12-24", "2028-12-24")),
    ]);
    let next = |rule| {
        let window = rules.next_window(rule, local("2026-12-30 18:00"))?;
        Some(format!("{} {}", window.start, window.end))
    };

    assert_eq!(next(1).unwrap(), "2026-12-30T16:00 2026-12-30T22:00");
    assert_eq!(next(2).unwrap(), "2026-12-31T10:00 2026-12-31T11:00");
    assert_eq!(next(3), None);
    assert_eq!(next(4).unwrap(), "2028-12-24T16:00 2028-12-24T22:00");
}

#[test]
fn rules_with_errors_are_reported_and_left_out() {
    let list = [
        rule(1, "16:00", "22:00", on(&[])),
        rule(1, "16:00", "22:00", dates("2027-01-03", "2027-01-02")),
        rule(1, "16:00~15", "16:30~15", daily()),
        rule(1, "16:00", "25:00", daily()),
        rule(1, "16:00~61", "22:00", daily()),
        rule(1, "16:00", "22:00", dates("2027-02-29", "2027-03-01")),
        rule(2, "16:00", "22:00", daily()),
    ];

    let problems = problems(&list);
    assert_eq!(problems.len(), 6, "{problems:?}");
    assert_eq!(problems[0], (0, ProblemKind::NoDays));
    assert_eq!(problems[1], (1, ProblemKind::LastBeforeFirst));
    let too_short = ProblemKind::TooShort {
        length_minutes: 30,
        ranges_minutes: 30,
    };
    assert_eq!(problems[2], (2, too_short));
    for (i, (rule, kind)) in problems.iter().enumerate().skip(3) {
        assert_eq!(*rule, i);
        assert!(matches!(kind, ProblemKind::Invalid { .. }), "{kind:?}");
    }
    let (rules, _) = Rules::new(&list, Warsaw, SEED, date("2026-12-30"));
    assert_eq!(rules.at(local("2027-01-03 18:00")), Some(6));
}

#[test]
fn a_window_just_longer_than_its_ranges_is_fine() {
    assert_eq!(problems(&[rule(1, "16:00~15", "16:31~15", daily())]), []);
    // Over midnight.
    assert_eq!(problems(&[rule(1, "23:50~15", "00:21~15", daily())]), []);
}

#[test]
fn rules_which_meet_with_different_ranges_get_a_warning() {
    let list = [
        rule(1, "16:00", "20:00~15", daily()),
        rule(2, "20:00", "23:00", daily()),
    ];

    let meets = |other| ProblemKind::Meets {
        other,
        time: "20:00".into(),
    };
    assert_eq!(problems(&list), [(0, meets(1)), (1, meets(0))]);
    assert!(!meets(1).is_error());
}

#[test]
fn rules_which_never_meet_get_no_warning() {
    let ends = |repeats| rule(1, "16:00", "20:00~15", repeats);
    let starts = |repeats| rule(2, "20:00", "23:00", repeats);

    let mut off = starts(daily());
    off.enabled = false;
    for list in [
        [
            ends(on(&[Weekday::Monday])),
            starts(on(&[Weekday::Tuesday])),
        ],
        [ends(daily()), off],
        // The date replaces the other one.
        [
            ends(dates("2027-01-02", "2027-01-02")),
            starts(on(&[Weekday::Saturday])),
        ],
        // It has passed.
        [ends(also_on("2026-12-24", "2026-12-24")), starts(daily())],
    ] {
        assert_eq!(problems(&list), [], "{list:?}");
    }
    // Over midnight, on different days.
    let list = [
        rule(1, "20:00", "02:00~15", on(&[Weekday::Monday])),
        rule(2, "02:00", "06:00", on(&[Weekday::Tuesday])),
    ];
    assert_eq!(problems(&list).len(), 2);
}
