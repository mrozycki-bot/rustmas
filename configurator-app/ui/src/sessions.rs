//! Screen 2: the sessions of the backend, and starting a capture.

use std::time::Duration;

use rustmas_configurator_app_bridge::{Settings, driver::Options};
use serde_json::json;
use wasm_bindgen_futures::spawn_local;
use webapi_model::capture::{
    CaptureKind, CaptureSessionList, CaptureSessionState, CaptureSessionSummary, CaptureView,
    MAX_CAPTURE_LIGHT_COUNT,
};
use yew::prelude::*;

use crate::{
    app::{Screen, kind_name},
    tauri,
};

#[derive(Properties, PartialEq)]
pub struct SessionsProps {
    pub list: CaptureSessionList,
    pub on_refresh: Callback<()>,
    pub on_go: Callback<Screen>,
}

/// How large a session is, for people.
pub fn size_text(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes < 1024 * 1024 {
        format!("{} KiB", bytes.div_ceil(1024))
    } else {
        format!("{:.1} MiB", bytes as f64 / MIB)
    }
}

#[function_component(Sessions)]
pub fn sessions(props: &SessionsProps) -> Html {
    let kind = use_state(|| CaptureKind::ThreeD);
    let count = use_state(|| "500".to_owned());
    let debug_images = use_state(|| false);
    let error = use_state(|| None::<String>);

    let start = {
        let (kind, count, debug_images, error) = (
            kind.clone(),
            count.clone(),
            debug_images.clone(),
            error.clone(),
        );
        let on_go = props.on_go.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let light_count = match count.trim().parse::<usize>() {
                Ok(n) if (1..=MAX_CAPTURE_LIGHT_COUNT).contains(&n) => n,
                _ => {
                    error.set(Some(format!(
                        "The number of lights is from 1 to {MAX_CAPTURE_LIGHT_COUNT}"
                    )));
                    return;
                }
            };
            let (on_go, error, kind, debug_images) =
                (on_go.clone(), error.clone(), *kind, *debug_images);
            spawn_local(async move {
                match tauri::call::<Settings>("settings_get", json!({})).await {
                    Ok(settings) => on_go.emit(Screen::Capture(Options {
                        kind,
                        light_count: Some(light_count),
                        session: None,
                        redo: Vec::new(),
                        settle: Duration::from_millis(settings.settle_ms),
                        debug_images,
                    })),
                    Err(reason) => error.set(Some(reason)),
                }
            });
        })
    };

    let refresh = {
        let on_refresh = props.on_refresh.clone();
        Callback::from(move |_| on_refresh.emit(()))
    };
    let settings = {
        let on_go = props.on_go.clone();
        Callback::from(move |_| on_go.emit(Screen::Server))
    };

    html! {
        <div class="screen">
            <h1>{"Sessions"}</h1>
            <div class="row">
                <button class="secondary" onclick={refresh}>{"Refresh"}</button>
                <button class="secondary" onclick={settings}>{"Server"}</button>
            </div>
            <form class="card" onsubmit={start}>
                <h2>{"New capture"}</h2>
                <label>
                    <input type="radio" name="kind" checked={*kind == CaptureKind::ThreeD}
                        onchange={let kind = kind.clone(); Callback::from(move |_| kind.set(CaptureKind::ThreeD))} />
                    {" 3D: four sides of the tree"}
                </label>
                <label>
                    <input type="radio" name="kind" checked={*kind == CaptureKind::TwoD}
                        onchange={let kind = kind.clone(); Callback::from(move |_| kind.set(CaptureKind::TwoD))} />
                    {" 2D: lights laid out flat, one side"}
                </label>
                <label>{"Number of lights"}
                    <input type="number" min="1" max={MAX_CAPTURE_LIGHT_COUNT.to_string()} value={(*count).clone()}
                        oninput={let count = count.clone(); Callback::from(move |e: InputEvent| {
                            count.set(e.target_dyn_into::<web_sys::HtmlInputElement>().map(|i| i.value()).unwrap_or_default())
                        })} />
                </label>
                <label>
                    <input type="checkbox" checked={*debug_images}
                        onchange={let d = debug_images.clone(); Callback::from(move |e: Event| {
                            d.set(e.target_dyn_into::<web_sys::HtmlInputElement>().is_some_and(|i| i.checked()))
                        })} />
                    {" Keep the debug images (needs much more space on the backend)"}
                </label>
                <button type="submit">{"Start"}</button>
                if let Some(message) = &*error { <p class="error">{ message.clone() }</p> }
            </form>
            if props.list.sessions.is_empty() {
                <p>{"There are no sessions yet."}</p>
            }
            { for props.list.sessions.iter().rev().map(|session| html! {
                <SessionRow key={session.id.clone()} session={session.clone()}
                    on_refresh={props.on_refresh.clone()} on_go={props.on_go.clone()} />
            }) }
        </div>
    }
}

#[derive(Properties, PartialEq)]
struct RowProps {
    session: CaptureSessionSummary,
    on_refresh: Callback<()>,
    on_go: Callback<Screen>,
}

#[function_component(SessionRow)]
fn session_row(props: &RowProps) -> Html {
    let session = &props.session;
    let redo = use_state(Vec::<CaptureView>::new);
    let confirm_delete = use_state(|| false);
    let busy = use_state(|| false);
    let error = use_state(|| None::<String>);

    let state = match session.state {
        CaptureSessionState::Active => "holds the lights",
        CaptureSessionState::Inactive => "",
        CaptureSessionState::Damaged => "damaged",
    };
    let usable = session.state != CaptureSessionState::Damaged;
    let all_views = session.kind.map(CaptureKind::views).unwrap_or(&[]);

    let resume = {
        let session = session.clone();
        let redo = redo.clone();
        let (on_go, error) = (props.on_go.clone(), error.clone());
        Callback::from(move |_| {
            let (session, redo, on_go, error) = (
                session.clone(),
                (*redo).clone(),
                on_go.clone(),
                error.clone(),
            );
            spawn_local(async move {
                match tauri::call::<Settings>("settings_get", json!({})).await {
                    Ok(settings) => on_go.emit(Screen::Capture(Options {
                        kind: session.kind.unwrap_or(CaptureKind::ThreeD),
                        light_count: None,
                        session: Some(session.id.clone()),
                        redo,
                        settle: Duration::from_millis(settings.settle_ms),
                        debug_images: false,
                    })),
                    Err(reason) => error.set(Some(reason)),
                }
            });
        })
    };
    let run = |command: &'static str| {
        let id = session.id.clone();
        let (busy, error, on_refresh) = (busy.clone(), error.clone(), props.on_refresh.clone());
        let confirm_delete = confirm_delete.clone();
        Callback::from(move |_| {
            let id = id.clone();
            let (busy, error, on_refresh) = (busy.clone(), error.clone(), on_refresh.clone());
            confirm_delete.set(false);
            busy.set(true);
            spawn_local(async move {
                let result = tauri::call::<()>(command, json!({ "id": id })).await;
                busy.set(false);
                match result {
                    Ok(()) => on_refresh.emit(()),
                    Err(reason) => error.set(Some(reason)),
                }
            });
        })
    };
    let result = {
        let (id, on_go) = (session.id.clone(), props.on_go.clone());
        Callback::from(move |_| on_go.emit(Screen::Result { id: id.clone() }))
    };

    html! {
        <div class="card">
            <h2>{ session.id.clone() }</h2>
            <p>
                { match (session.kind, session.light_count) {
                    (Some(kind), Some(count)) => format!("{} session, {count} lights. ", kind_name(kind)),
                    _ => String::new(),
                } }
                { format!("{} of {} views captured. {} ", session.completed_views.len(), all_views.len(), size_text(session.size_bytes)) }
                { state }
            </p>
            if let Some(problem) = &session.problem { <p class="error">{ problem.clone() }</p> }
            if usable {
                <div class="row">
                    { for all_views.iter().filter(|view| session.completed_views.contains(view)).map(|&view| html! {
                        <label>
                            <input type="checkbox" checked={redo.contains(&view)}
                                onchange={let redo = redo.clone(); Callback::from(move |e: Event| {
                                    let mut now = (*redo).clone();
                                    let on = e.target_dyn_into::<web_sys::HtmlInputElement>().is_some_and(|i| i.checked());
                                    now.retain(|v| *v != view);
                                    if on { now.push(view); }
                                    redo.set(now);
                                })} />
                            { format!(" redo {view}") }
                        </label>
                    }) }
                </div>
                <div class="row">
                    <button onclick={resume} disabled={*busy || (session.complete && redo.is_empty())}>
                        { if session.complete { "Capture the chosen views again" } else { "Resume" } }
                    </button>
                    if !session.completed_views.is_empty() {
                        <button class="secondary" onclick={result}>{"Result"}</button>
                    }
                    if session.state == CaptureSessionState::Active {
                        <button class="secondary" onclick={run("session_release")} disabled={*busy}>{"Release the lights"}</button>
                    }
                </div>
            }
            <div class="row">
                if *confirm_delete {
                    <button class="danger" onclick={run("session_delete")} disabled={*busy}>{"Yes, delete it with all its pictures (no undo)"}</button>
                    <button class="secondary" onclick={let c = confirm_delete.clone(); Callback::from(move |_| c.set(false))}>{"No"}</button>
                } else {
                    <button class="secondary" onclick={let c = confirm_delete.clone(); Callback::from(move |_| c.set(true))} disabled={*busy}>{"Delete"}</button>
                }
            </div>
            if let Some(message) = &*error { <p class="error">{ message.clone() }</p> }
        </div>
    }
}
