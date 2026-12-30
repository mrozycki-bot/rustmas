use gloo_timers::callback::Interval;
use rustmas_webapi_client::schedule::NextChange;
use yew::{Html, Properties, UseReducerHandle, html};

use super::{dates, texts::Names};
use crate::{
    i18n::{Translator, use_t},
    state::AppState,
};

/// `22:51`, `tomorrow 16:12` or `Sat 15:20`; `until` if the text before it says until when.
fn when(t: &Translator, change: &NextChange, until: bool) -> String {
    let time = dates::time_of(&change.at);
    let (Some(day), Some(today)) = (
        dates::day(&change.at),
        dates::today(change.timestamp, &change.at),
    ) else {
        return time.to_owned();
    };
    match day - today {
        0 => time.to_owned(),
        1 => {
            let message = if until {
                "schedule-until-tomorrow"
            } else {
                "schedule-tomorrow"
            };
            t.t_args(message, &[("time", time.to_owned().into())])
        }
        2..=6 => format!("{} {time}", dates::weekday(t, day)),
        _ => format!("{} {time}", dates::short(t, day)),
    }
}

#[derive(Properties, PartialEq)]
pub struct ScheduleStatusProps {
    pub state: UseReducerHandle<AppState>,
    /// In the middle of a sentence.
    #[prop_or_default]
    pub inline: bool,
}

/// "On schedule until 22:51", "Changed by hand, until 22:51" or "Evening mix starts 16:12". Nothing if
/// the schedule doesn't decide what plays.
#[yew::function_component(ScheduleStatus)]
pub fn schedule_status(props: &ScheduleStatusProps) -> Html {
    let t = use_t();
    let update = yew::use_force_update();
    // At midnight, tomorrow becomes today.
    yew::use_effect_with((), move |_| {
        let ticks = Interval::new(60_000, move || update.force_update());
        move || drop(ticks)
    });

    let state = &props.state;
    let following = &state.following;
    if !following.scheduled {
        return html! {};
    }
    let lights_on = state.current.is_some();
    let with_time = |message: &str, change: &NextChange| {
        t.t_args(message, &[("time", when(&t, change, true).into())])
    };
    let text = match (&following.next_change, following.held) {
        (Some(change), true) => with_time("schedule-held", change),
        (None, true) => t.t("schedule-held-forever"),
        (Some(change), false) if lights_on => with_time("schedule-until", change),
        (None, false) if lights_on => t.t("schedule-as-planned"),
        (Some(change), false) => match &change.plays {
            Some(plays) => {
                let name = Names::new(state).name(plays);
                let time = when(&t, change, false);
                t.t_args(
                    "schedule-starts",
                    &[("name", name.into()), ("time", time.into())],
                )
            }
            // It should play now, but can't be played.
            None => with_time("schedule-until", change),
        },
        (None, false) => t.t("schedule-nothing-else"),
    };
    let text = if props.inline {
        let mut chars = text.chars();
        let first = chars.next().map(|c| c.to_lowercase().to_string());
        first.unwrap_or_default() + chars.as_str()
    } else {
        text
    };
    html! { { text } }
}
