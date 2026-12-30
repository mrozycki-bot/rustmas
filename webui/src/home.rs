//! The one page of the app: the scene, and the panels (or the settings) floating on it.

use futures_util::future::abortable;
use wasm_bindgen::{JsCast, closure::Closure};
use yew::{Callback, Html, Properties, html};
use yew_router::prelude::use_navigator;

use crate::{
    Route,
    animations::AnimationPanel,
    camera_bar::{CameraBar, DragMode},
    edits::EditQueue,
    i18n::{AnimationTexts, use_t},
    icons,
    notify::use_notifier,
    parameters::ParametersPanel,
    playlist_edits::PlaylistEdits,
    playlists::PlaylistsPanel,
    scene::{Focus, Scene, SceneHandle, prefers_reduced_motion, use_view_shortcuts},
    schedule::ScheduleStatus,
    settings::{Page, Settings},
    state::{Action, AppState, Ops, Pick},
    transport::{PlaylistStatus, Transport},
    window,
};

/// The width at and under which the phone layout is used (same as the stylesheet's).
const PHONE_WIDTH: f64 = 900.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Animations,
    Playlists,
    Parameters,
    View,
}

fn is_phone() -> bool {
    web_sys::window()
        .and_then(|w| w.inner_width().ok())
        .and_then(|w| w.as_f64())
        .is_some_and(|w| w <= PHONE_WIDTH)
}

/// Whether the phone layout is shown, following the window's width.
#[yew::hook]
fn use_is_phone() -> bool {
    let phone = yew::use_state(is_phone);
    yew::use_effect_with((), {
        let phone = phone.clone();
        move |_| {
            let listener = web_sys::window().and_then(|window| {
                let closure = Closure::<dyn Fn()>::new(move || phone.set(is_phone()));
                window
                    .add_event_listener_with_callback("resize", closure.as_ref().unchecked_ref())
                    .ok()
                    .map(|()| (window, closure))
            });
            move || {
                if let Some((window, closure)) = listener {
                    let _ = window.remove_event_listener_with_callback(
                        "resize",
                        closure.as_ref().unchecked_ref(),
                    );
                }
            }
        }
    });
    *phone
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

fn drag_mode_key(animation_id: &str) -> String {
    format!("rustmas.drag-mode.{animation_id}")
}

/// The user's last choice for this animation, or painting for one that takes pointer input.
fn stored_drag_mode(animation_id: &str) -> DragMode {
    match storage().and_then(|s| s.get_item(&drag_mode_key(animation_id)).ok().flatten()) {
        Some(mode) if mode == "orbit" => DragMode::Orbit,
        _ => DragMode::Paint,
    }
}

fn store_drag_mode(animation_id: &str, mode: DragMode) {
    if let Some(storage) = storage() {
        let value = match mode {
            DragMode::Orbit => "orbit",
            DragMode::Paint => "paint",
        };
        let _ = storage.set_item(&drag_mode_key(animation_id), value);
    }
}

#[derive(Properties, PartialEq)]
pub struct HomeProps {
    /// The page of the settings shown, if any.
    pub settings: Option<Page>,
}

#[yew::function_component(Home)]
pub fn home(props: &HomeProps) -> Html {
    let api = yew::use_context::<rustmas_webapi_client::RustmasApiClient>().expect("an API client");
    let notify = use_notifier();
    let t = use_t();
    let navigator = use_navigator().expect("a router");
    let state = yew::use_reducer_eq(AppState::default);
    let ops = Ops {
        param_edits: (*yew::use_memo((), |_| EditQueue::default())).clone(),
        event_edits: (*yew::use_memo((), |_| EditQueue::default())).clone(),
        playlist_edits: (*yew::use_memo((), |_| PlaylistEdits::default())).clone(),
        api: api.clone(),
        dispatch: state.dispatcher(),
        notify: notify.clone(),
        t: t.clone(),
    };
    let handle = yew::use_memo((), |_| SceneHandle::default());
    let handle = (*handle).clone();
    let phone = use_is_phone();
    let sheet_open = yew::use_state(|| false);
    let tab = yew::use_state(|| Tab::Animations);
    // Which of the two windows on the left of a desktop is in front.
    let left = yew::use_state(|| Tab::Animations);
    let auto_rotate = yew::use_state(|| !prefers_reduced_motion());
    let drag_mode_changes = yew::use_state(|| 0u32);

    use_view_shortcuts(handle.clone(), {
        let auto_rotate = auto_rotate.clone();
        Callback::from(move |()| auto_rotate.set(false))
    });

    yew::use_effect_with((), {
        let ops = ops.clone();
        move |_| {
            ops.load();
            let live = ops.follow();
            move || drop(live)
        }
    });

    yew::use_effect_with(state.playlists_revision, {
        let ops = ops.clone();
        move |_| {
            // An answer to an earlier request must not arrive after a later one.
            let (load, handle) = abortable(async move { ops.load_playlists().await });
            wasm_bindgen_futures::spawn_local(async move {
                let _ = load.await;
            });
            move || handle.abort()
        }
    });

    // The translations of the animations, again for another language or other animations.
    yew::use_effect_with((t.locale().clone(), state.animations.clone()), {
        let dispatch = state.dispatcher();
        move |(locale, animations)| {
            if animations.is_some() {
                let language = locale.code().to_owned();
                wasm_bindgen_futures::spawn_local(async move {
                    match api.animation_translations(&language).await {
                        Ok(texts) => {
                            dispatch.dispatch(Action::Translated(AnimationTexts::new(texts)))
                        }
                        Err(e) => {
                            // The names stay in English.
                            log::error!("Couldn't load the translations of the animations: {e}");
                            dispatch.dispatch(Action::Translated(AnimationTexts::default()));
                        }
                    }
                });
            }
        }
    });

    // Again when the name of the animation gets known or translated.
    yew::use_effect_with(state.stopped_text(&t), move |text| {
        notify.stopped(text.clone());
    });

    yew::use_effect_with((handle.clone(), *auto_rotate), |(handle, on)| {
        handle.set_auto_rotate(*on);
    });

    let on_settings = props.settings.is_some();
    let current = state.current_animation();
    let name = state.current_name();
    let lights_on = state.current.is_some();

    let drag_mode = current
        .filter(|a| a.pointer_input)
        .map(|a| stored_drag_mode(&a.id));
    let on_drag_mode = {
        let current = state.current.clone();
        let changes = drag_mode_changes.clone();
        Callback::from(move |mode| {
            if let Some(id) = &current {
                store_drag_mode(id, mode);
                changes.set(*changes + 1);
            }
        })
    };

    let focus = match (phone, on_settings, *sheet_open) {
        (false, _, _) => Focus {
            cx: 0.5,
            cy: 0.49,
            h: 0.6,
        },
        (true, true, _) => Focus {
            cx: 0.5,
            cy: 0.6,
            h: 0.6,
        },
        (true, false, true) => Focus {
            cx: 0.5,
            cy: 0.21,
            h: 0.22,
        },
        (true, false, false) => Focus {
            cx: 0.5,
            cy: 0.5,
            h: 0.6,
        },
    };

    let on_pick = {
        let state = state.clone();
        let ops = ops.clone();
        let tab = tab.clone();
        Callback::from(move |pick: Pick| {
            if state.dirty() {
                state.dispatch(Action::AskSwitch(pick));
                tab.set(Tab::Parameters);
            } else {
                let name = state.pick_name(&pick);
                ops.pick(pick, name);
            }
        })
    };
    let on_pick_animation = {
        let on_pick = on_pick.clone();
        let current = state.current.clone();
        Callback::from(move |animation: rustmas_webapi_client::Animation| {
            if current.as_deref() != Some(animation.id.as_str()) {
                on_pick.emit(Pick::Animation(animation.id));
            }
        })
    };
    let show_tab = {
        let (tab, left) = (tab.clone(), left.clone());
        Callback::from(move |which: Tab| {
            tab.set(which);
            if matches!(which, Tab::Animations | Tab::Playlists) {
                left.set(which);
            }
        })
    };
    const LEFT: [Tab; 2] = [Tab::Animations, Tab::Playlists];
    let left_tabs = window::tabs(
        &[t.t("tab-animations"), t.t("tab-playlists")],
        LEFT.iter().position(|which| *which == *left).unwrap_or(0),
        &show_tab.reform(|i: usize| LEFT[i]),
    );
    let left_class = |which: Tab| {
        let shown = if *tab == which { "shown" } else { "" };
        let behind = if *left == which { "" } else { "behind" };
        format!("{shown} {behind}")
    };

    let turn_off = {
        let ops = ops.clone();
        Callback::from(move |_| ops.turn_off())
    };
    let next = {
        let ops = ops.clone();
        Callback::from(move |_| ops.step(true))
    };
    let held = state.following.held;
    let go_back = {
        let ops = ops.clone();
        Callback::from(move |_: yew::MouseEvent| ops.return_to_schedule())
    };
    let toggle_settings = {
        let navigator = navigator.clone();
        Callback::from(move |_| {
            if on_settings {
                navigator.push(&Route::Home);
            } else {
                navigator.push(&Route::Settings {
                    section: "schedule".into(),
                });
            }
        })
    };
    let open_sheet = {
        let sheet_open = sheet_open.clone();
        Callback::from(move |_| sheet_open.set(true))
    };
    let close_sheet = {
        let sheet_open = sheet_open.clone();
        Callback::from(move |_| sheet_open.set(false))
    };
    let on_auto_rotate = {
        let auto_rotate = auto_rotate.clone();
        Callback::from(move |on| auto_rotate.set(on))
    };

    let on_interact = {
        let auto_rotate = auto_rotate.clone();
        Callback::from(move |()| auto_rotate.set(false))
    };

    let shown = |which: Tab| if *tab == which { "shown" } else { "" };
    let status_dot = if lights_on {
        "dot status on"
    } else {
        "dot status"
    };

    html! {
        <>
            <Scene handle={handle.clone()} points={state.points.clone()} {focus} {phone}
                paint={drag_mode == Some(DragMode::Paint)}
                on_interact={on_interact} />

            <header class="top">
                <div class="brand">
                    { icons::star() }
                    <h1 class="wordmark">{ "Rustmas" }</h1>
                </div>
                <div class={if held { "now-playing window desktop-only held" } else {
                        "now-playing window desktop-only"
                    }}>
                    <span class={status_dot} aria-hidden="true"></span>
                    if state.playlist.is_none() && lights_on && !state.following.scheduled {
                        <span class="label">{ t.t("now-playing") }</span>
                    }
                    <div class="lines">
                        <div class="line">
                            // Only the name is announced, not the time counting down.
                            <span class="name" aria-live="polite">
                                { name.clone().unwrap_or_else(|| t.t("lights-off")) }
                            </span>
                            if let Some(playlist) = &state.playlist {
                                <span class="label">
                                    <PlaylistStatus playlist={playlist.clone()}
                                        received={state.playlist_received} />
                                </span>
                            }
                        </div>
                        if state.following.scheduled {
                            <div class="sub"><ScheduleStatus state={state.clone()} /></div>
                        }
                    </div>
                    if let Some(playlist) = &state.playlist {
                        <Transport ops={ops.clone()} paused={playlist.paused} />
                    }
                    if held {
                        <button type="button" class="btn gold" onclick={go_back.clone()}
                            aria-label={t.t("schedule-return")}>
                            <span class="wide-only">{ t.t("schedule-return") }</span>
                            <span class="narrow-only">{ t.t("schedule-return-short") }</span>
                        </button>
                    }
                </div>
                <div class="top-actions">
                    <button type="button" class={if lights_on { "btn" } else { "btn on" }}
                        aria-label={t.t("turn-off-label")} title={t.t("turn-off-label")}
                        onclick={turn_off}>
                        { icons::power() }<span class="desktop-only">{ t.t("turn-off") }</span>
                    </button>
                    <button type="button" class={if on_settings { "btn on" } else { "btn" }}
                        aria-label={t.t("settings")} aria-pressed={on_settings.to_string()}
                        onclick={toggle_settings}>
                        { icons::gear() }<span class="desktop-only">{ t.t("settings") }</span>
                    </button>
                </div>
            </header>

            if let Some(page) = &props.settings {
                <Settings page={page.clone()} state={state.clone()} ops={ops.clone()} />
            } else {
                if !*sheet_open {
                    if held {
                        <div class="held-bar window phone-only">
                            <span><ScheduleStatus state={state.clone()} /></span>
                            <button type="button" class="btn" onclick={go_back}
                                aria-label={t.t("schedule-return")}>
                                { t.t("schedule-return-short") }
                            </button>
                        </div>
                    }
                    <div class="controls-bar">
                        <div class="current window">
                            <span class={status_dot} aria-hidden="true"></span>
                            <span class="two-lines">
                                <span class="name">{ name.clone().unwrap_or_else(|| t.t("lights-off")) }</span>
                                if let Some(playlist) = &state.playlist {
                                    <span class="sub">
                                        <PlaylistStatus playlist={playlist.clone()} short=true
                                            received={state.playlist_received} />
                                    </span>
                                } else if state.following.scheduled && !held {
                                    <span class="sub"><ScheduleStatus state={state.clone()} /></span>
                                }
                            </span>
                            if state.playlist.is_some() {
                                <button type="button" class="btn ico" onclick={next}
                                    aria-label={t.t("playlist-next")} title={t.t("playlist-next")}>
                                    { icons::next() }
                                </button>
                            }
                        </div>
                        <button type="button" class="btn gold" onclick={open_sheet}>
                            { icons::sliders() }{ t.t("controls") }
                        </button>
                    </div>
                }
                <div class={if *sheet_open { "sheet window open" } else { "sheet window" }}>
                    <div class="phone-only">
                        { window::tab(&t.t("controls"), Some((close_sheet, t.t("controls-hide")))) }
                    </div>
                    <div class="sheet-tabs">
                        <div class="segmented" role="tablist" aria-label={t.t("controls")}>
                            { for [(Tab::Animations, "tab-animations"), (Tab::Playlists, "tab-playlists"),
                                    (Tab::Parameters, "tab-parameters"), (Tab::View, "tab-view")].into_iter().map(|(which, label)| {
                                let on = *tab == which;
                                let onclick = {
                                    let show_tab = show_tab.clone();
                                    Callback::from(move |_| show_tab.emit(which))
                                };
                                html! {
                                    <button type="button" role="tab" aria-selected={on.to_string()}
                                        class={if on { "item sel" } else { "item" }} {onclick}>
                                        { t.t(label) }
                                    </button>
                                }
                            }) }
                        </div>
                    </div>
                    <AnimationPanel animations={state.translated_animations()}
                        current={state.current.clone()} on_pick={on_pick_animation}
                        tabs={left_tabs.clone()} class={left_class(Tab::Animations)} />
                    <PlaylistsPanel state={state.clone()} ops={ops.clone()} {on_pick}
                        tabs={left_tabs} class={left_class(Tab::Playlists)} />
                    <ParametersPanel state={state.clone()} ops={ops.clone()}
                        class={shown(Tab::Parameters)} />
                    <CameraBar handle={handle.clone()} auto_rotate={*auto_rotate} {on_auto_rotate}
                        {drag_mode} {on_drag_mode} class={shown(Tab::View)} />
                </div>
            }
        </>
    }
}
