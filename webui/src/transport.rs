//! The playlist playing: its position and the time left, and the buttons to steer it.

use gloo_timers::callback::Interval;
use rustmas_webapi_client::state::PlayingPlaylist;
use yew::{Callback, Html, Properties, html};

use crate::{
    i18n::{Translator, use_t},
    icons,
    state::Ops,
};

/// Seconds as `4:12`, or `1:04:12`.
fn countdown(seconds: u32) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// A length such as `10 min` or `1 h 30 min`.
pub fn duration(t: &Translator, seconds: u32) -> String {
    let (minutes, rest) = (seconds / 60, seconds % 60);
    if rest > 0 && minutes < 60 {
        return countdown(seconds);
    }
    let (hours, minutes) = (minutes / 60, minutes % 60);
    let minutes = (minutes > 0 || hours == 0)
        .then(|| t.t_args("duration-minutes", &[("count", minutes.into())]));
    let hours = (hours > 0).then(|| t.t_args("duration-hours", &[("count", hours.into())]));
    let parts: Vec<String> = [hours, minutes].into_iter().flatten().collect();
    parts.join(" ")
}

#[derive(Properties, PartialEq)]
pub struct PlaylistStatusProps {
    pub playlist: PlayingPlaylist,
    /// When it was received, in milliseconds.
    pub received: f64,
    /// Without the name, for a narrow place.
    #[prop_or_default]
    pub short: bool,
}

/// "Evening mix 2/6, 4:12 left", counting down.
#[yew::function_component(PlaylistStatus)]
pub fn playlist_status(props: &PlaylistStatusProps) -> Html {
    let t = use_t();
    let update = yew::use_force_update();
    let playlist = &props.playlist;
    let runs = !playlist.paused && !playlist.waiting;
    yew::use_effect_with(runs, move |&runs| {
        let ticks = runs.then(|| Interval::new(1000, move || update.force_update()));
        move || drop(ticks)
    });

    let elapsed = if runs {
        ((js_sys::Date::now() - props.received) / 1000.0).max(0.0) as u32
    } else {
        0
    };
    let left = countdown(playlist.seconds_left.saturating_sub(elapsed));
    let message = match (playlist.waiting, playlist.paused, props.short) {
        (true, ..) => "playlist-waiting",
        (false, true, _) => "playlist-paused",
        (false, false, true) => "playlist-left-short",
        (false, false, false) => "playlist-left",
    };
    let status = t.t_args(message, &[("time", left.into())]);
    let place = format!("{}/{}", playlist.position, playlist.entry_count);
    let name = (!props.short).then(|| format!("{} ", playlist.name));
    html! { <>{ name }{ place }{ ", " }{ status }</> }
}

#[derive(Properties, PartialEq)]
pub struct TransportProps {
    pub ops: Ops,
    pub paused: bool,
}

/// Previous, pause and next.
#[yew::function_component(Transport)]
pub fn transport(props: &TransportProps) -> Html {
    let t = use_t();
    let ops = &props.ops;
    let paused = props.paused;
    let step = |forward: bool| {
        let ops = ops.clone();
        Callback::from(move |_| ops.step(forward))
    };
    let pause = {
        let ops = ops.clone();
        Callback::from(move |_| ops.pause(!paused))
    };
    let (label, icon) = if paused {
        (t.t("playlist-continue"), icons::play())
    } else {
        (t.t("playlist-pause"), icons::pause())
    };
    html! {
        <span class="transport">
            <button type="button" class="btn" aria-label={t.t("playlist-previous")}
                title={t.t("playlist-previous")} onclick={step(false)}>{ icons::previous() }</button>
            <button type="button" class={if paused { "btn on" } else { "btn" }}
                aria-label={label.clone()} title={label} onclick={pause}>{ icon }</button>
            <button type="button" class="btn" aria-label={t.t("playlist-next")}
                title={t.t("playlist-next")} onclick={step(true)}>{ icons::next() }</button>
        </span>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_countdown_has_two_digits_for_seconds() {
        assert_eq!([0, 65, 3912].map(countdown), ["0:00", "1:05", "1:05:12"]);
    }
}
