use rustmas_webapi_client::schedule::{Rule, SchedulePreview};
use yew::{Callback, Html, Properties, html};

use super::{
    dates,
    texts::{self, Names},
};
use crate::i18n::use_t;

const DAYS: i64 = 7;
const MINUTES: i64 = 24 * 60;

/// Only blocks at least this long have their times written on them.
const WITH_TIMES: i64 = 200;

fn percent(minutes: i64) -> f64 {
    minutes as f64 * 100.0 / MINUTES as f64
}

#[derive(Properties, PartialEq)]
pub struct WeekProps {
    pub preview: SchedulePreview,
    pub rules: Vec<Rule>,
    pub names: Names,
    /// Someone clicked on a time of this rule.
    pub on_rule: Callback<usize>,
}

/// The next seven days, with the times as they will be.
#[yew::function_component(Week)]
pub fn week(props: &WeekProps) -> Html {
    let t = use_t();
    let preview = &props.preview;
    let minutes = |time: &str| Some(dates::day(time)? * MINUTES + dates::minutes(time)?);
    let Some(now) = minutes(&preview.now) else {
        return html! {};
    };
    let today = now.div_euclid(MINUTES);
    let windows: Vec<_> = preview
        .windows
        .iter()
        .filter_map(|w| {
            // The rules may have changed since.
            let rule = props.rules.get(w.rule)?;
            Some((w.rule, rule, minutes(&w.start)?, minutes(&w.end)?))
        })
        .collect();

    let rows = (today..today + DAYS).map(|day| {
        let midnight = day * MINUTES;
        let name = if day == today {
            t.t("schedule-today")
        } else {
            let (weekday, date) = (dates::weekday(&t, day), dates::day_of_month(&t, day));
            format!("{weekday} {date}")
        };
        let blocks = windows.iter().filter_map(|&(index, rule, start, end)| {
            let from = (start - midnight).max(0);
            let to = (end - midnight).min(MINUTES);
            if from >= to {
                return None;
            }
            let (starts, ends) = (start >= midnight, end <= midnight + MINUTES);
            let end_time = |to: i64| match to {
                MINUTES => "24:00".to_owned(),
                to => dates::time(to),
            };
            let times = texts::range(&t, &dates::time(from), &end_time(to));
            let title = format!("{}, {times}", props.names.name(&rule.plays));
            // What goes on from the day before or into the next one has only one of the times.
            let shown = match (starts && from > 0, ends && to < MINUTES) {
                _ if to - from < WITH_TIMES => None,
                (true, true) => Some(times),
                (true, false) => {
                    Some(t.t_args("schedule-from", &[("time", dates::time(from).into())]))
                }
                (false, true) => Some(t.t_args("schedule-to", &[("time", dates::time(to).into())])),
                (false, false) => None,
            };
            let style = format!(
                "left: {:.2}%; width: {:.2}%; {}",
                percent(from),
                percent(to - from),
                props.names.color(&rule.plays)
            );
            Some(html! {
                <button type="button" class="blk" {style} title={title.clone()}
                    aria-label={format!("{name}: {title}")}
                    onclick={props.on_rule.reform(move |_| index)}>
                    <span>{ shown }</span>
                </button>
            })
        });
        html! {
            <>
                <span class={if day == today { "day today" } else { "day" }}>{ &name }</span>
                <div class="lane">
                    { for [25, 50, 75].map(|x| html! { <i style={format!("left: {x}%")}></i> }) }
                    { for blocks }
                    if day == today {
                        <span class="nowline"
                            style={format!("left: {:.2}%", percent(now - midnight))}></span>
                    }
                </div>
            </>
        }
    });
    html! {
        <div class="week">
            <span></span>
            <div class="axis" aria-hidden="true">
                { for [0, 6, 12, 18, 24].map(|hour| html! {
                    <span style={format!("left: {:.2}%", percent(hour * 60))}>
                        { format!("{hour:02}:00") }
                    </span>
                }) }
            </div>
            { for rows }
        </div>
    }
}
