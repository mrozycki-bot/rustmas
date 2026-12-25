//! Screen 2: the sessions of the backend, and starting a capture.

use std::time::Duration;

use rustmas_configurator_app_bridge::{Settings, Translator, driver::Options};
use serde_json::json;
use wasm_bindgen_futures::spawn_local;
use webapi_model::capture::{
    CaptureKind, CaptureSessionList, CaptureSessionState, CaptureSessionSummary, CaptureSource,
    CaptureView, MAX_CAPTURE_LIGHT_COUNT, MAX_CAPTURE_NAME_LENGTH,
};
use yew::prelude::*;

use crate::{app::Screen, dates, tauri, words};

#[derive(Properties, PartialEq)]
pub struct SessionsProps {
    pub list: CaptureSessionList,
    pub on_refresh: Callback<()>,
    pub on_go: Callback<Screen>,
}

#[function_component(Sessions)]
pub fn sessions(props: &SessionsProps) -> Html {
    let t = use_context::<Translator>().unwrap_or_default();
    let kind = use_state(|| CaptureKind::ThreeD);
    let name = use_state(String::new);
    let count = use_state(|| "500".to_owned());
    let debug_images = use_state(|| true);
    let error = use_state(|| None::<String>);

    let parsed_count = count
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|n| (1..=MAX_CAPTURE_LIGHT_COUNT).contains(n));
    let required_space =
        parsed_count.map(|n| words::estimated_capture_bytes(*kind, n, *debug_images));
    let available_space = props.list.available_space_bytes;
    let space_line = words::sessions_space_line(&t, required_space, available_space);
    let space_tight = matches!(
        (required_space, available_space),
        (Some(required), Some(available)) if required > available
    );

    let start = {
        let (kind, name, count, debug_images, error, t) = (
            kind.clone(),
            name.clone(),
            count.clone(),
            debug_images.clone(),
            error.clone(),
            t.clone(),
        );
        let on_go = props.on_go.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let light_count = match count.trim().parse::<usize>() {
                Ok(n) if (1..=MAX_CAPTURE_LIGHT_COUNT).contains(&n) => n,
                _ => {
                    error.set(Some(t.t_args(
                        "sessions-light-count-invalid",
                        &[("max", MAX_CAPTURE_LIGHT_COUNT.into())],
                    )));
                    return;
                }
            };
            let (on_go, error, kind, debug_images) =
                (on_go.clone(), error.clone(), *kind, *debug_images);
            let name = Some(name.trim().to_owned()).filter(|name| !name.is_empty());
            spawn_local(async move {
                match tauri::call::<Settings>("settings_get", json!({})).await {
                    Ok(settings) => on_go.emit(Screen::Capture(Options {
                        kind,
                        name,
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

    // There is nothing to do with the others here: they are managed in the web UI.
    let shown: Vec<_> = (props.list.sessions.iter().rev())
        .filter(|session| !session.archived && session.source == CaptureSource::Captured)
        .collect();

    html! {
        <div class="screen">
            <h1>{ t.t("sessions-title") }</h1>
            <div class="row">
                <button class="secondary" onclick={refresh}>{ t.t("sessions-refresh") }</button>
                <button class="secondary" onclick={settings}>{ t.t("sessions-server") }</button>
            </div>
            if props.list.physical_endpoints == Some(0) {
                <p class="warning">{ t.t("sessions-no-physical-endpoints") }</p>
            }
            <form class="card" onsubmit={start}>
                <h2>{ t.t("sessions-new-title") }</h2>
                <label>{ t.t("sessions-name-label") }
                    <input type="text" autocomplete="off" maxlength={MAX_CAPTURE_NAME_LENGTH.to_string()}
                        placeholder={dates::today(&t)} value={(*name).clone()}
                        oninput={let name = name.clone(); Callback::from(move |e: InputEvent| {
                            name.set(e.target_dyn_into::<web_sys::HtmlInputElement>().map(|i| i.value()).unwrap_or_default())
                        })} />
                </label>
                <label>
                    <input type="radio" name="kind" checked={*kind == CaptureKind::ThreeD}
                        onchange={let kind = kind.clone(); Callback::from(move |_| kind.set(CaptureKind::ThreeD))} />
                    { format!(" {}", t.t("sessions-kind-3d")) }
                </label>
                <label>
                    <input type="radio" name="kind" checked={*kind == CaptureKind::TwoD}
                        onchange={let kind = kind.clone(); Callback::from(move |_| kind.set(CaptureKind::TwoD))} />
                    { format!(" {}", t.t("sessions-kind-2d")) }
                </label>
                <label>{ t.t("sessions-light-count-label") }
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
                    { format!(" {}", t.t("sessions-debug-images-label")) }
                </label>
                if let Some(line) = space_line {
                    <p class={ if space_tight { "warning" } else { "hint" } }>{ line }</p>
                }
                <button type="submit">{ t.t("sessions-start") }</button>
                if let Some(message) = &*error { <p class="error">{ message.clone() }</p> }
            </form>
            if shown.is_empty() {
                <p>{ t.t("sessions-empty") }</p>
            }
            { for shown.into_iter().map(|session| html! {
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
    let t = use_context::<Translator>().unwrap_or_default();
    let session = &props.session;
    let redo = use_state(Vec::<CaptureView>::new);
    let confirm_delete = use_state(|| false);
    let busy = use_state(|| false);
    let error = use_state(|| None::<String>);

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
                        name: None,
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

    let date = (session.created_at.as_deref()).and_then(|at| dates::local(&t, at));
    let summary = words::session_summary(
        &t,
        session.kind,
        session.light_count,
        session.completed_views.len(),
        all_views.len(),
        &words::size_text(session.size_bytes),
        session.state,
    );

    html! {
        <div class="card">
            <h2>{ words::capture_title(session.name.as_deref(), date.as_deref(), &session.id) }</h2>
            if let (Some(_), Some(date)) = (&session.name, &date) { <p class="hint">{ date }</p> }
            <p>{ summary }</p>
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
                            { format!(" {}", t.t_args("sessions-redo-view", &[("view", words::view_name(&t, view).into())])) }
                        </label>
                    }) }
                </div>
                <div class="row">
                    <button onclick={resume} disabled={*busy || (session.complete && redo.is_empty())}>
                        { if session.complete { t.t("sessions-redo-chosen") } else { t.t("sessions-resume") } }
                    </button>
                    if !session.completed_views.is_empty() {
                        <button class="secondary" onclick={result}>{ t.t("sessions-result") }</button>
                    }
                    if session.state == CaptureSessionState::Active {
                        <button class="secondary" onclick={run("session_release")} disabled={*busy}>{ t.t("sessions-release") }</button>
                    }
                </div>
            }
            <div class="row">
                if *confirm_delete {
                    <button class="danger" onclick={run("session_delete")} disabled={*busy}>
                        { t.t("sessions-delete-confirm") }
                    </button>
                    <button class="secondary" onclick={let c = confirm_delete.clone(); Callback::from(move |_| c.set(false))}>
                        { t.t("sessions-delete-cancel") }
                    </button>
                } else {
                    <button class="secondary" onclick={let c = confirm_delete.clone(); Callback::from(move |_| c.set(true))} disabled={*busy}>
                        { t.t("sessions-delete") }
                    </button>
                }
            </div>
            if let Some(message) = &*error { <p class="error">{ message.clone() }</p> }
        </div>
    }
}
