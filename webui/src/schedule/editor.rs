use gloo_timers::future::TimeoutFuture;
use rustmas_webapi_client::{
    RustmasApiClient,
    schedule::{
        DateRange, Moment, PreviewScheduleRequest, Problem, Repeats, Rule, Scheduled, Weekday,
        Window,
    },
};
use web_sys::{HtmlInputElement, HtmlSelectElement};
use yew::{Callback, Html, Properties, TargetCast, UseStateHandle, html};

use super::{
    dates,
    texts::{self, Names},
    use_latest,
};
use crate::{i18n::use_t, icons, notify::use_notifier};

/// How long to wait for more changes before asking the backend.
const PAUSE_MS: u32 = 120;

/// The random ranges to choose from, in minutes.
const RANGES: [u32; 7] = [0, 5, 10, 15, 30, 45, 60];

/// A rule being edited.
#[derive(Clone, PartialEq)]
pub struct Draft {
    /// Its place and how it was; `None` for a new one.
    pub original: Option<(usize, Rule)>,
    pub rule: Rule,
}

impl Draft {
    pub fn of(index: usize, rule: Rule) -> Self {
        Self {
            original: Some((index, rule.clone())),
            rule,
        }
    }

    pub fn new(plays: Scheduled) -> Self {
        let moment = |time: &str| Moment {
            time: time.into(),
            range_minutes: 30,
        };
        Self {
            original: None,
            rule: Rule {
                enabled: true,
                plays,
                start: moment("16:00"),
                end: moment("23:00"),
                repeats: every_day(),
            },
        }
    }
}

fn every_day() -> Repeats {
    Repeats::Weekly {
        days: Weekday::ALL.into(),
        between: None,
    }
}

/// As the value of an option, which has to be a string.
fn to_option(plays: &Scheduled) -> String {
    match plays {
        Scheduled::Playlist { playlist_id } => format!("p:{playlist_id}"),
        Scheduled::Animation { animation_id } => format!("a:{animation_id}"),
    }
}

fn from_option(value: &str) -> Option<Scheduled> {
    match value.split_once(':')? {
        ("p", id) => Some(Scheduled::Playlist {
            playlist_id: id.parse().ok()?,
        }),
        ("a", id) => Some(Scheduled::Animation {
            animation_id: id.into(),
        }),
        _ => None,
    }
}

/// What the backend says about a rule.
#[derive(Clone, PartialEq)]
struct Checked {
    rule: Rule,
    next: Option<Window>,
    today: String,
    problems: Vec<Problem>,
    /// The rules which the problems are about.
    rules: Vec<Rule>,
}

#[derive(Properties, PartialEq)]
pub struct EditorProps {
    pub draft: Draft,
    /// The rules of the schedule.
    pub rules: Vec<Rule>,
    pub names: Names,
    /// The date in the time zone of the backend.
    pub today: String,
    pub on_save: Callback<Rule>,
    /// `None` for a new rule.
    pub on_delete: Option<Callback<()>>,
    pub on_close: Callback<()>,
}

#[yew::function_component(Editor)]
pub fn editor(props: &EditorProps) -> Html {
    let api = yew::use_context::<RustmasApiClient>().expect("an API client");
    let notify = use_notifier();
    let t = use_t();
    let rule: UseStateHandle<Rule> = yew::use_state(|| props.draft.rule.clone());
    let checked = yew::use_state(|| None::<Checked>);
    let what = yew::use_node_ref();
    let is_new = props.draft.original.is_none();

    yew::use_effect_with((), {
        let what = what.clone();
        move |_| {
            if let Some(what) = what.cast::<HtmlSelectElement>() {
                let _ = what.focus();
                what.scroll_into_view_with_bool(false);
            }
        }
    });

    use_latest((*rule).clone(), {
        let (api, checked, rule) = (api.clone(), checked.clone(), rule.clone());
        let (notify, message) = (notify.clone(), t.t("error-schedule-check"));
        let mut rules = props.rules.clone();
        // As it would be stored.
        let index = match &props.draft.original {
            Some((index, _)) if *index < rules.len() => {
                rules[*index] = (*rule).clone();
                *index
            }
            _ => {
                rules.insert(0, (*rule).clone());
                0
            }
        };
        async move || {
            TimeoutFuture::new(PAUSE_MS).await;
            // It is checked as if it was on.
            rules[index].enabled = true;
            let request = PreviewScheduleRequest {
                rules: Some(rules.clone()),
                days: Some(1),
            };
            match api.preview_schedule(&request).await {
                Ok(mut answer) => {
                    answer.problems.retain(|problem| problem.rule == index);
                    checked.set(Some(Checked {
                        rule: (*rule).clone(),
                        next: answer.next.get(index).cloned().flatten(),
                        today: dates::date_of(&answer.now).to_owned(),
                        problems: answer.problems,
                        rules,
                    }));
                }
                Err(e) => notify.failure(&message, &e),
            }
        }
    });

    let edit = |change: Box<dyn Fn(&mut Rule)>| {
        let rule = rule.clone();
        move || {
            let mut changed = (*rule).clone();
            change(&mut changed);
            rule.set(changed);
        }
    };
    // Changes the rule with the value of an input.
    let on_input = |change: fn(&mut Rule, String)| {
        let rule = rule.clone();
        Callback::from(move |e: yew::Event| {
            let target = e.target_unchecked_into::<HtmlInputElement>();
            let mut changed = (*rule).clone();
            change(&mut changed, target.value());
            rule.set(changed);
        })
    };
    let on_range = |change: fn(&mut Rule, u32)| {
        let rule = rule.clone();
        Callback::from(move |e: yew::Event| {
            let target = e.target_unchecked_into::<HtmlSelectElement>();
            let mut changed = (*rule).clone();
            change(&mut changed, target.value().parse().unwrap_or(0));
            rule.set(changed);
        })
    };

    let on_what = {
        let rule = rule.clone();
        Callback::from(move |e: yew::Event| {
            let target = e.target_unchecked_into::<HtmlSelectElement>();
            if let Some(plays) = from_option(&target.value()) {
                rule.set(Rule {
                    plays,
                    ..(*rule).clone()
                });
            }
        })
    };
    let chosen = to_option(&rule.plays);
    let option = |plays: Scheduled, name: &str| {
        let value = to_option(&plays);
        html! {
            <option selected={value == chosen} value={value.clone()}>{ name.to_owned() }</option>
        }
    };
    let missing = props.names.missing(&rule.plays);

    let once = matches!(rule.repeats, Repeats::Dates { .. });
    let today = dates::day(&props.today).unwrap_or_default();
    let (tomorrow, next_month) = (dates::date(today + 1), dates::date(today + 30));
    let repeats =
        [(false, "schedule-weekly"), (true, "schedule-on-dates")].map(|(which, label)| {
            let on = once == which;
            let tomorrow = tomorrow.clone();
            let choose = edit(Box::new(move |rule| {
                rule.repeats = if which {
                    Repeats::Dates {
                        first: tomorrow.clone(),
                        last: tomorrow.clone(),
                        keep_weekly: false,
                    }
                } else {
                    every_day()
                };
            }));
            html! {
                <button type="button" role="radio" aria-checked={on.to_string()}
                    class={if on { "item sel" } else { "item" }}
                    onclick={move |_| if !on { choose() }}>
                    { t.t(label) }
                </button>
            }
        });

    let days = match &rule.repeats {
        Repeats::Dates {
            first,
            last,
            keep_weekly,
        } => {
            let on_first = on_input(|rule, value| {
                if let Repeats::Dates { first, last, .. } = &mut rule.repeats {
                    // The last date follows the first.
                    if *last == *first || *last < value {
                        *last = value.clone();
                    }
                    *first = value;
                }
            });
            let on_last = on_input(|rule, value| {
                if let Repeats::Dates { last, .. } = &mut rule.repeats {
                    *last = value;
                }
            });
            let keep = edit(Box::new(|rule| {
                if let Repeats::Dates { keep_weekly, .. } = &mut rule.repeats {
                    *keep_weekly = !*keep_weekly;
                }
            }));
            let keep_label = if first == last {
                "schedule-keep-day"
            } else {
                "schedule-keep-days"
            };
            html! {
                <div>
                    <div class="when">
                        <div>
                            <label class="lbl" for="rule-first">{ t.t("schedule-date") }</label>
                            <input class="field" type="date" id="rule-first"
                                value={first.clone()} onchange={on_first} />
                        </div>
                        <div>
                            <label class="lbl" for="rule-last">{ t.t("schedule-last-date") }</label>
                            <input class="field" type="date" id="rule-last"
                                aria-describedby="rule-last-about"
                                value={last.clone()} onchange={on_last} />
                            <span class="small" id="rule-last-about">
                                { t.t("schedule-last-date-about") }
                            </span>
                        </div>
                    </div>
                    <label class="check-row">
                        <input type="checkbox" checked={*keep_weekly}
                            onchange={move |_: yew::Event| keep()} />
                        { t.t(keep_label) }
                    </label>
                </div>
            }
        }
        Repeats::Weekly { days, .. } => {
            let chips = Weekday::ALL
                .iter()
                .zip(dates::weekday_buttons(&t))
                .map(|(&day, name)| {
                    let on = days.contains(&day);
                    let toggle = edit(Box::new(move |rule| {
                        if let Repeats::Weekly { days, .. } = &mut rule.repeats {
                            if days.contains(&day) {
                                days.retain(|d| *d != day);
                            } else {
                                days.push(day);
                                days.sort();
                            }
                        }
                    }));
                    html! {
                        <button type="button" class={if on { "chip on" } else { "chip" }}
                            aria-pressed={on.to_string()} onclick={move |_| toggle()}>
                            { name }
                        </button>
                    }
                });
            html! {
                <div role="group" aria-labelledby="rule-days">
                    <span class="lbl" id="rule-days">{ t.t("schedule-days") }</span>
                    <div class="days">{ for chips }</div>
                </div>
            }
        }
    };
    let between = match &rule.repeats {
        Repeats::Dates { .. } => html! {},
        Repeats::Weekly { between, .. } => {
            let range = (dates::date(today), next_month);
            let toggle = edit(Box::new(move |rule| {
                if let Repeats::Weekly { between, .. } = &mut rule.repeats {
                    *between = match between {
                        Some(_) => None,
                        None => Some(DateRange {
                            first: range.0.clone(),
                            last: range.1.clone(),
                        }),
                    };
                }
            }));
            let on_first = on_input(|rule, value| {
                if let Repeats::Weekly {
                    between: Some(between),
                    ..
                } = &mut rule.repeats
                {
                    if between.last < value {
                        between.last = value.clone();
                    }
                    between.first = value;
                }
            });
            let on_last = on_input(|rule, value| {
                if let Repeats::Weekly {
                    between: Some(between),
                    ..
                } = &mut rule.repeats
                {
                    between.last = value;
                }
            });
            html! {
                <div>
                    <label class="check-row">
                        <input type="checkbox" checked={between.is_some()}
                            onchange={move |_: yew::Event| toggle()} />
                        { t.t("schedule-between") }
                    </label>
                    if let Some(between) = between {
                        <div class="when">
                            <input class="field" type="date" value={between.first.clone()}
                                aria-label={t.t("schedule-first-date")} onchange={on_first} />
                            <input class="field" type="date" value={between.last.clone()}
                                aria-label={t.t("schedule-last-date")} onchange={on_last} />
                        </div>
                    }
                </div>
            }
        }
    };

    let moment = |legend: &str, label: &str, moment: &Moment, on_time, on_range| {
        let chosen = moment.range_minutes;
        let mut ranges = RANGES.to_vec();
        if !ranges.contains(&chosen) {
            ranges.push(chosen);
            ranges.sort();
        }
        let options = ranges.into_iter().map(|range| {
            let name = match range {
                0 => t.t("schedule-exactly"),
                range => format!("± {range} min"),
            };
            html! {
                <option value={range.to_string()} selected={range == chosen}>{ name }</option>
            }
        });
        html! {
            <fieldset>
                <legend class="lbl">{ t.t(legend) }</legend>
                <div class="pair">
                    <input class="field" type="time" aria-label={t.t(label)}
                        value={moment.time.clone()} onchange={on_time} />
                    <select class="field" aria-label={t.t("schedule-random")} onchange={on_range}>
                        { for options }
                    </select>
                </div>
            </fieldset>
        }
    };
    let start = moment(
        "schedule-start",
        "schedule-start-time",
        &rule.start,
        on_input(|rule, value| rule.start.time = value),
        on_range(|rule, range| rule.start.range_minutes = range),
    );
    let end = moment(
        "schedule-end",
        "schedule-end-time",
        &rule.end,
        on_input(|rule, value| rule.end.time = value),
        on_range(|rule, range| rule.end.range_minutes = range),
    );

    let current = checked.as_ref().filter(|checked| checked.rule == *rule);
    let has_error = |checked: &Checked| checked.problems.iter().any(|p| p.kind.is_error());
    // While the backend looks at a change, what it said before stays.
    let summary = checked.as_ref().map(|checked| {
        let text = |problem: &Problem| texts::problem(&t, problem, &checked.rules, &props.names);
        if let Some(error) = checked.problems.iter().find(|p| p.kind.is_error()) {
            return html! { <div class="info bad"><p>{ text(error) }</p></div> };
        }
        let shown = &checked.rule;
        let moment = |exactly: &str, between: &str, moment: &Moment| {
            let middle = dates::minutes(&moment.time).unwrap_or_default();
            let range = i64::from(moment.range_minutes);
            if range == 0 {
                return t.t_args(exactly, &[("time", moment.time.clone().into())]);
            }
            let (from, to) = (dates::time(middle - range), dates::time(middle + range));
            t.t_args(between, &[("from", from.into()), ("to", to.into())])
        };
        let next_day = dates::minutes(&shown.end.time) <= dates::minutes(&shown.start.time);
        let mut times = format!(
            "{}, {}",
            moment(
                "schedule-starts-at",
                "schedule-starts-between",
                &shown.start
            ),
            moment("schedule-ends-at", "schedule-ends-between", &shown.end),
        );
        if next_day {
            times += " ";
            times += &t.t("schedule-next-day");
        }
        times += ".";
        let random = shown.start.range_minutes + shown.end.range_minutes > 0;
        let one_day = matches!(&shown.repeats, Repeats::Dates { first, last, .. } if first == last);
        if random {
            let message = if one_day {
                "schedule-is-random"
            } else {
                "schedule-is-random-daily"
            };
            times += " ";
            times += &t.t(message);
        }
        let next = checked.next.as_ref().and_then(|window| {
            let day = dates::day(&window.start)?;
            let name = if Some(day) == dates::day(&checked.today) {
                t.t("schedule-today")
            } else {
                let (weekday, date) = (dates::weekday(&t, day), dates::short(&t, day));
                format!("{} {date}", dates::capitalized(&weekday))
            };
            let (start, end) = (dates::time_of(&window.start), dates::time_of(&window.end));
            Some(format!("{name}: {}", texts::range(&t, start, end)))
        });
        html! {
            <>
                <div class="info">
                    <p>{ times }</p>
                    <p><b>{ next.unwrap_or_else(|| t.t("schedule-passed")) }</b></p>
                </div>
                { for checked.problems.iter().map(|problem| html! {
                    <div class="info warn"><p>{ text(problem) }</p></div>
                }) }
            </>
        }
    });

    let save = {
        let (on_save, rule) = (props.on_save.clone(), rule.clone());
        Callback::from(move |_: yew::MouseEvent| on_save.emit((*rule).clone()))
    };
    let title = if is_new {
        "schedule-add"
    } else {
        "schedule-edit-title"
    };
    html! {
        <div class="editor">
            <div class="back-row">
                <button type="button" class="btn ico plain" onclick={props.on_close.reform(|_| ())}
                    aria-label={t.t("schedule-back")} title={t.t("schedule-back")}>
                    { icons::chevron_left() }
                </button>
                <h3>{ t.t(title) }</h3>
            </div>
            <div>
                <label class="lbl" for="rule-what">{ t.t("schedule-what") }</label>
                <select class="field" id="rule-what" ref={what} onchange={on_what}>
                    if missing {
                        { option(rule.plays.clone(), &props.names.name(&rule.plays)) }
                    }
                    if !props.names.playlists.is_empty() {
                        <optgroup label={t.t("tab-playlists")}>
                            { for props.names.playlists.iter().map(|(id, name)| {
                                option(Scheduled::Playlist { playlist_id: *id }, name)
                            }) }
                        </optgroup>
                    }
                    <optgroup label={t.t("schedule-one-animation")}>
                        { for props.names.animations.iter().map(|(id, name)| {
                            option(Scheduled::Animation { animation_id: id.clone() }, name)
                        }) }
                    </optgroup>
                </select>
            </div>
            <div>
                <span class="lbl" id="rule-repeats">{ t.t("schedule-repeats") }</span>
                <div class="segmented" role="radiogroup" aria-labelledby="rule-repeats">
                    { for repeats }
                </div>
            </div>
            { days }
            <div class="when">{ start }{ end }</div>
            <div class="summary" role="status">{ summary }</div>
            { between }
            <div class="row">
                <button type="button" class="btn gold" onclick={save}
                    disabled={current.is_none_or(has_error)}>
                    { t.t("schedule-save") }
                </button>
                <button type="button" class="btn" onclick={props.on_close.reform(|_| ())}>
                    { t.t("schedule-cancel") }
                </button>
                if let Some(on_delete) = &props.on_delete {
                    <span class="grow"></span>
                    <button type="button" class="btn danger" onclick={on_delete.reform(|_| ())}>
                        { t.t("schedule-delete") }
                    </button>
                }
            </div>
        </div>
    }
}
