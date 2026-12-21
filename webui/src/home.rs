//! The one page of the app: the scene, and the panels (or the settings) floating on it.

use wasm_bindgen::{JsCast, closure::Closure};
use yew::{Callback, Html, Properties, html};
use yew_router::prelude::use_navigator;

use crate::{
    Route,
    animations::AnimationPanel,
    camera_bar::{CameraBar, DragMode},
    icons,
    notify::use_notifier,
    parameters::ParametersPanel,
    scene::{Focus, Scene, SceneHandle, prefers_reduced_motion, use_view_shortcuts},
    settings::Settings,
    state::{Action, AppState, Ops},
};

/// The width at and under which the phone layout is used (same as the stylesheet's).
const PHONE_WIDTH: f64 = 900.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Animations,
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
    /// The settings section shown, if any.
    pub settings: Option<String>,
}

#[yew::function_component(Home)]
pub fn home(props: &HomeProps) -> Html {
    let api = yew::use_context::<rustmas_webapi_client::RustmasApiClient>().expect("an API client");
    let notify = use_notifier();
    let navigator = use_navigator().expect("a router");
    let state = yew::use_reducer(AppState::default);
    let ops = Ops {
        api,
        dispatch: state.dispatcher(),
        notify,
    };
    let handle = yew::use_memo((), |_| SceneHandle::default());
    let handle = (*handle).clone();
    let phone = use_is_phone();
    let sheet_open = yew::use_state(|| false);
    let tab = yew::use_state(|| Tab::Animations);
    let auto_rotate = yew::use_state(|| !prefers_reduced_motion());
    let drag_mode_changes = yew::use_state(|| 0u32);

    use_view_shortcuts(handle.clone(), {
        let auto_rotate = auto_rotate.clone();
        Callback::from(move |()| auto_rotate.set(false))
    });

    yew::use_effect_with((), {
        let ops = ops.clone();
        move |_| ops.load()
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
        Callback::from(move |animation: rustmas_webapi_client::Animation| {
            if state.current.as_deref() == Some(animation.id.as_str()) {
                return;
            }
            if state.dirty {
                state.dispatch(Action::AskSwitch(animation.id));
                tab.set(Tab::Parameters);
            } else {
                ops.switch(animation.id, animation.name);
            }
        })
    };

    let turn_off = {
        let ops = ops.clone();
        Callback::from(move |_| ops.turn_off())
    };
    let toggle_settings = {
        let navigator = navigator.clone();
        Callback::from(move |_| {
            if on_settings {
                navigator.push(&Route::Home);
            } else {
                navigator.push(&Route::Settings {
                    section: "events".into(),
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

    let shown = |t: Tab| if *tab == t { "shown" } else { "" };
    let status_dot = if lights_on {
        "dot status on"
    } else {
        "dot status"
    };

    html! {
        <>
            <Scene handle={handle.clone()} {focus} {phone}
                paint={drag_mode == Some(DragMode::Paint)}
                on_interact={on_interact} />

            <header class="top">
                <div class="brand">
                    { icons::star() }
                    <h1 class="wordmark">{ "Rustmas" }</h1>
                </div>
                <div class="now-playing glass desktop-only" aria-live="polite">
                    <span class={status_dot} aria-hidden="true"></span>
                    if let Some(name) = &name {
                        <span class="label">{ "Now playing" }</span>
                        <span class="name">{ name }</span>
                    } else {
                        <span class="name">{ "Lights off" }</span>
                    }
                </div>
                <div class="top-actions">
                    <button type="button" class={if lights_on { "btn glass" } else { "btn glass on" }}
                        aria-label="Turn the lights off" title="Turn the lights off"
                        onclick={turn_off}>
                        { icons::power() }<span class="desktop-only">{ "Off" }</span>
                    </button>
                    <button type="button" class={if on_settings { "btn glass on" } else { "btn glass" }}
                        aria-label="Settings" aria-pressed={on_settings.to_string()}
                        onclick={toggle_settings}>
                        { icons::gear() }<span class="desktop-only">{ "Settings" }</span>
                    </button>
                </div>
            </header>

            if let Some(section) = &props.settings {
                <Settings section={section.clone()} state={state.clone()} />
            } else {
                if !*sheet_open {
                    <div class="controls-bar">
                        <div class="current glass">
                            <span class={status_dot} aria-hidden="true"></span>
                            <span class="name">{ name.clone().unwrap_or_else(|| "Lights off".into()) }</span>
                        </div>
                        <button type="button" class="btn gold" onclick={open_sheet}>
                            { icons::sliders() }{ "Controls" }
                        </button>
                    </div>
                }
                <div class={if *sheet_open { "sheet glass open" } else { "sheet glass" }}>
                    <div class="sheet-tabs">
                        <div class="segmented" role="tablist" aria-label="Controls">
                            { for [(Tab::Animations, "Animations"), (Tab::Parameters, "Parameters"),
                                    (Tab::View, "View")].into_iter().map(|(t, label)| {
                                let on = *tab == t;
                                let onclick = {
                                    let tab = tab.clone();
                                    Callback::from(move |_| tab.set(t))
                                };
                                html! {
                                    <button type="button" role="tab" aria-selected={on.to_string()}
                                        class={if on { "item sel" } else { "item" }} {onclick}>
                                        { label }
                                    </button>
                                }
                            }) }
                        </div>
                        <button type="button" class="btn ico plain" aria-label="Hide controls"
                            onclick={close_sheet}>{ icons::chevron_down() }</button>
                    </div>
                    <AnimationPanel animations={state.animations.clone()}
                        current={state.current.clone()} {on_pick}
                        class={shown(Tab::Animations)} />
                    <ParametersPanel state={state.clone()} ops={ops.clone()}
                        class={shown(Tab::Parameters)} />
                    <CameraBar handle={handle.clone()} auto_rotate={*auto_rotate} {on_auto_rotate}
                        {drag_mode} {on_drag_mode} class={shown(Tab::View)} />
                </div>
            }
        </>
    }
}
