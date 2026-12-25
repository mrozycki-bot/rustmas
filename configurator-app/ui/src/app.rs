//! The screens. Their state is a plain enum in the root component; no router is needed.

use rustmas_configurator_app_bridge::{
    CameraSource, CaptureMessage, Locale, Outcome, Reply, Request, ResultOutcome, Settings,
    Translator,
    driver::{AimReason, Answer, Level, Options, Question},
};
use serde_json::json;
use wasm_bindgen::{JsCast, closure::Closure};
use wasm_bindgen_futures::spawn_local;
use web_sys::VisibilityState;
use webapi_model::capture::{CaptureKind, CaptureSessionList, CaptureView};
use yew::prelude::*;

use crate::{
    camera,
    capture::{self, CaptureAction, CaptureState},
    dates,
    lights::Lights,
    review::Review,
    sessions::Sessions,
    tauri,
    trunk::Trunk,
    words,
};

#[derive(Clone, PartialEq)]
pub enum Screen {
    Server,
    Sessions,
    Capture(Options),
    Result { id: String },
    Review { id: String, view: CaptureView },
    Lights { id: String, view: CaptureView },
    Trunk { id: String, view: CaptureView },
}

fn browser_languages() -> Vec<String> {
    let Some(window) = web_sys::window() else {
        return Vec::new();
    };
    let navigator = window.navigator();
    let mut tags: Vec<String> = navigator
        .languages()
        .iter()
        .filter_map(|v| v.as_string())
        .collect();
    if tags.is_empty()
        && let Some(one) = navigator.language()
    {
        tags.push(one);
    }
    tags
}

fn apply_document_locale(t: &Translator) {
    if let Some(document) = web_sys::window().and_then(|w| w.document()) {
        document.set_title(&words::app_title(t));
        if let Some(root) = document.document_element() {
            let _ = root.set_attribute("lang", t.locale().code());
        }
    }
}

fn sync_system_language(translator: UseStateHandle<Translator>) {
    let fallback = browser_languages();
    spawn_local(async move {
        if let Ok(resolved) =
            tauri::call::<Locale>("system_language", json!({ "fallback": fallback })).await
            && *translator.locale() != resolved
        {
            translator.set(Translator::new(&resolved));
        }
    });
}

#[function_component(App)]
pub fn app() -> Html {
    let translator = use_state(|| Translator::new(&Locale::negotiate(browser_languages())));
    let screen = use_state(|| Screen::Server);
    let list = use_state(|| None::<CaptureSessionList>);

    use_effect_with((*translator).clone(), |current| {
        apply_document_locale(current);
        || ()
    });

    // Resolve the OS language from the native core/plugin, and re-check if the OS language
    // changes or the app returns from the background.
    {
        let translator = translator.clone();
        use_effect_with((), move |()| {
            sync_system_language(translator.clone());
            let window = web_sys::window();
            let document = window.as_ref().and_then(web_sys::Window::document);

            let on_lang_change = {
                let translator = translator.clone();
                Closure::<dyn FnMut()>::new(move || {
                    let next = Locale::negotiate(browser_languages());
                    if *translator.locale() != next {
                        translator.set(Translator::new(&next));
                    }
                    sync_system_language(translator.clone());
                })
            };
            if let Some(window) = &window {
                let _ = window.add_event_listener_with_callback(
                    "languagechange",
                    on_lang_change.as_ref().unchecked_ref(),
                );
            }

            let on_visibility = {
                let translator = translator.clone();
                let document = document.clone();
                Closure::<dyn FnMut()>::new(move || {
                    if document
                        .as_ref()
                        .is_some_and(|d| d.visibility_state() == VisibilityState::Visible)
                    {
                        sync_system_language(translator.clone());
                    }
                })
            };
            if let Some(document) = &document {
                let _ = document.add_event_listener_with_callback(
                    "visibilitychange",
                    on_visibility.as_ref().unchecked_ref(),
                );
            }

            move || {
                if let Some(window) = &window {
                    let _ = window.remove_event_listener_with_callback(
                        "languagechange",
                        on_lang_change.as_ref().unchecked_ref(),
                    );
                }
                if let Some(document) = &document {
                    let _ = document.remove_event_listener_with_callback(
                        "visibilitychange",
                        on_visibility.as_ref().unchecked_ref(),
                    );
                }
            }
        });
    }

    // A page which has been reloaded must not leave a capture running which nobody sees: it would
    // keep the lights. Stopping one which is not there does nothing.
    use_effect_with((), |()| {
        spawn_local(async {
            let _ = tauri::call::<()>("capture_cancel", json!({})).await;
        });
        || ()
    });

    let go = {
        let screen = screen.clone();
        Callback::from(move |next: Screen| screen.set(next))
    };
    let connected = {
        let screen = screen.clone();
        let list = list.clone();
        Callback::from(move |new: CaptureSessionList| {
            list.set(Some(new));
            screen.set(Screen::Sessions);
        })
    };
    let refresh = {
        let list = list.clone();
        let screen = screen.clone();
        Callback::from(move |()| {
            let list = list.clone();
            let screen = screen.clone();
            spawn_local(async move {
                match tauri::call::<CaptureSessionList>("sessions_list", json!({})).await {
                    Ok(new) => list.set(Some(new)),
                    // Probably the server is gone: the first screen says what is wrong.
                    Err(_) => screen.set(Screen::Server),
                }
            });
        })
    };

    html! {
        <ContextProvider<Translator> context={(*translator).clone()}>
            <main>
                {
                    match (*screen).clone() {
                        Screen::Server => html! { <Server on_connected={connected} /> },
                        Screen::Sessions => html! {
                            <Sessions
                                list={(*list).clone().unwrap_or(CaptureSessionList {
                                    sessions: Vec::new(),
                                    physical_endpoints: None,
                                    available_space_bytes: None,
                                })}
                                on_refresh={refresh.clone()}
                                on_go={go.clone()}
                            />
                        },
                        Screen::Capture(options) => {
                            let back = {
                                let go = go.clone();
                                let refresh = refresh.clone();
                                Callback::from(move |outcome: Outcome| {
                                    refresh.emit(());
                                    match outcome {
                                        Outcome::Complete { session } => go.emit(Screen::Result { id: session }),
                                        _ => go.emit(Screen::Sessions),
                                    }
                                })
                            };
                            html! { <CaptureScreen options={options} on_done={back} /> }
                        }
                        Screen::Result { id } => html! {
                            <ResultScreen id={id} on_go={go.clone()} />
                        },
                        Screen::Review { id, view } => html! {
                            <Review id={id} view={view} on_go={go.clone()} />
                        },
                        Screen::Lights { id, view } => html! {
                            <Lights id={id} view={view} on_go={go.clone()} />
                        },
                        Screen::Trunk { id, view } => html! {
                            <Trunk id={id} view={view} on_go={go.clone()} />
                        },
                    }
                }
            </main>
        </ContextProvider<Translator>>
    }
}

#[derive(Properties, PartialEq)]
struct ServerProps {
    on_connected: Callback<CaptureSessionList>,
}

/// Screen 1: where the backend is.
#[function_component(Server)]
fn server(props: &ServerProps) -> Html {
    let t = use_context::<Translator>().unwrap_or_default();
    let server = use_state(String::new);
    let settle = use_state(|| "300".to_owned());
    let native = use_state(|| false);
    let busy = use_state(|| false);
    let error = use_state(|| None::<String>);

    {
        let server = server.clone();
        let settle = settle.clone();
        let native = native.clone();
        use_effect_with((), move |()| {
            spawn_local(async move {
                if let Ok(settings) = tauri::call::<Settings>("settings_get", json!({})).await {
                    server.set(settings.server);
                    settle.set(settings.settle_ms.to_string());
                    native.set(settings.camera == CameraSource::Native);
                }
            });
            || ()
        });
    }

    let connect = {
        let server = server.clone();
        let settle = settle.clone();
        let native = native.clone();
        let busy = busy.clone();
        let error = error.clone();
        let on_connected = props.on_connected.clone();
        let t = t.clone();
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let (server, settle, native) = ((*server).clone(), (*settle).clone(), *native);
            let (busy, error, on_connected, t) =
                (busy.clone(), error.clone(), on_connected.clone(), t.clone());
            busy.set(true);
            error.set(None);
            spawn_local(async move {
                let result = connect(server, settle, native, &t).await;
                busy.set(false);
                match result {
                    Ok(list) => on_connected.emit(list),
                    Err(message) => error.set(Some(message)),
                }
            });
        })
    };
    let on_server = {
        let server = server.clone();
        Callback::from(move |e: InputEvent| server.set(input_value(&e)))
    };
    let on_settle = {
        let settle = settle.clone();
        Callback::from(move |e: InputEvent| settle.set(input_value(&e)))
    };

    html! {
        <form class="screen" onsubmit={connect}>
            <h1>{ words::app_title(&t) }</h1>
            <p>{ t.t("server-intro") }</p>
            <label>{ t.t("server-address-label") }
                <input type="text" inputmode="url" spellcheck="false" autocapitalize="none" autocomplete="off"
                    placeholder="http://192.168.1.10:8081/" value={(*server).clone()} oninput={on_server} />
            </label>
            <label>{ t.t("server-settle-label") }
                <input type="number" min="0" max="10000" value={(*settle).clone()} oninput={on_settle} />
            </label>
            <p class="hint">{ t.t("server-settle-hint") }</p>
            <label>
                <input type="checkbox" checked={*native}
                    onchange={let native = native.clone(); Callback::from(move |e: Event| {
                        native.set(e.target_dyn_into::<web_sys::HtmlInputElement>().is_some_and(|i| i.checked()))
                    })} />
                { format!(" {}", t.t("server-native-camera-label")) }
            </label>
            <p class="hint">{ t.t("server-camera-hint") }</p>
            <button type="submit" disabled={*busy}>
                { if *busy { t.t("server-connecting") } else { t.t("server-connect") } }
            </button>
            if let Some(message) = &*error {
                <p class="error">{ message.clone() }</p>
            }
        </form>
    }
}

fn input_value(event: &InputEvent) -> String {
    event
        .target_dyn_into::<web_sys::HtmlInputElement>()
        .map(|input| input.value())
        .unwrap_or_default()
}

async fn connect(
    server: String,
    settle: String,
    native: bool,
    t: &Translator,
) -> Result<CaptureSessionList, String> {
    let settle_ms: u64 = settle
        .trim()
        .parse()
        .map_err(|_| t.t("server-invalid-settle"))?;
    // Android 17 asks, and keeps the local network from an app which doesn't have the permission.
    let allowed = tauri::call::<bool>("local_network_permission", json!({}))
        .await
        .unwrap_or(true);
    tauri::call::<Settings>(
        "settings_set",
        json!({ "settings": {
            "server": server,
            "settle_ms": settle_ms,
            "camera": if native { CameraSource::Native } else { CameraSource::WebView },
        } }),
    )
    .await?;
    tauri::call::<CaptureSessionList>("sessions_list", json!({}))
        .await
        .map_err(|error| {
            if allowed {
                error
            } else {
                t.t_args("server-local-network-denied", &[("error", error.into())])
            }
        })
}

fn now_ms() -> u64 {
    let ms = web_sys::window()
        .and_then(|w| w.performance())
        .map_or_else(js_sys::Date::now, |p| p.now());
    ms.max(0.0) as u64
}

#[derive(Properties, PartialEq)]
struct CaptureProps {
    options: Options,
    on_done: Callback<Outcome>,
}

/// Screen 3: the camera preview, and the capture.
#[function_component(CaptureScreen)]
fn capture_screen(props: &CaptureProps) -> Html {
    let t = use_context::<Translator>().unwrap_or_default();
    let kind = props.options.kind;
    let state = use_reducer(|| CaptureState::new(t.clone(), kind));
    let video = use_node_ref();

    {
        let state = state.clone();
        use_effect_with(t.clone(), move |current| {
            state.dispatch(CaptureAction::Translator(current.clone()));
            || ()
        });
    }

    // The native camera shows its preview behind the web view, which then has to be see-through.
    use_effect_with((), |()| {
        spawn_local(async {
            if let Ok(settings) = tauri::call::<Settings>("settings_get", json!({})).await
                && settings.camera == CameraSource::Native
                && let Some(body) = web_sys::window()
                    .and_then(|w| w.document())
                    .and_then(|d| d.document_element())
            {
                let _ = body.class_list().add_1("native-camera");
            }
        });
        || {
            if let Some(root) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.document_element())
            {
                let _ = root.class_list().remove_1("native-camera");
            }
        }
    });

    {
        let state = state.clone();
        let video = video.clone();
        let options = props.options.clone();
        let on_done = props.on_done.clone();
        let t = t.clone();
        use_effect_with((), move |()| {
            start_capture(options, video, state, on_done, t);
            || ()
        });
    }

    {
        let state = state.clone();
        use_effect_with(state.progress.is_some(), move |active| {
            let active = *active;
            let window = web_sys::window();
            let interval = if active {
                window.as_ref().and_then(|w| {
                    let state = state.clone();
                    let callback = Closure::<dyn FnMut()>::new(move || {
                        state.dispatch(CaptureAction::Tick(now_ms()));
                    });
                    let handle = w
                        .set_interval_with_callback_and_timeout_and_arguments_0(
                            callback.as_ref().unchecked_ref(),
                            1000,
                        )
                        .ok()?;
                    Some((handle, callback))
                })
            } else {
                None
            };
            move || {
                if let (Some(w), Some((handle, _callback))) = (window, interval) {
                    w.clear_interval_with_handle(handle);
                }
            }
        });
    }

    let reply_aim = {
        let state = state.clone();
        Callback::from(move |id: u64| {
            state.dispatch(CaptureAction::Answered);
            spawn_local(async move {
                reply(id, Reply::Aimed(Ok(()))).await;
            });
        })
    };
    let reply_answer = {
        let state = state.clone();
        Callback::from(move |(id, answer): (u64, Answer)| {
            state.dispatch(CaptureAction::Answered);
            spawn_local(async move {
                reply(id, Reply::Answer(answer)).await;
            });
        })
    };
    let stop = {
        let state = state.clone();
        Callback::from(move |_| {
            state.dispatch(CaptureAction::Stopping);
            spawn_local(async {
                let _ = tauri::call::<()>("capture_cancel", json!({})).await;
            });
        })
    };

    let progress = state.progress.map(|progress| {
        let percent = (progress.done * 100)
            .checked_div(progress.total)
            .unwrap_or(0);
        html! {
            <div class="progress">
                <div class="progress-header">
                    <span class="progress-side">{ words::progress_side(&t, state.kind, progress.view) }</span>
                    <span class="progress-counts">{ words::progress_counts(&t, progress.done, progress.total, progress.found) }</span>
                </div>
                <div class="bar"><div class="fill" style={format!("width: {percent}%")}></div></div>
                <div class="progress-timing">
                    <span>{ words::elapsed_line(&t, progress.elapsed_secs()) }</span>
                    <span>{ words::eta_line(&t, progress.eta_secs()) }</span>
                </div>
            </div>
        }
    });

    let detection_mark = state
        .progress
        .zip(state.last_detection.as_ref())
        .zip(state.camera_size)
        .map(|((_, detection), (width, height))| {
            let class = if capture::is_detected(detection) {
                "ring found"
            } else {
                "ring missing"
            };
            let radius = f64::from(width.min(height)) * 0.025;
            html! {
                <svg
                    class="viewfinder-marks"
                    viewBox={format!("0 0 {width} {height}")}
                    preserveAspectRatio="xMidYMid slice"
                >
                    <circle
                        class={class}
                        cx={detection.x.to_string()}
                        cy={detection.y.to_string()}
                        r={format!("{radius:.1}")}
                    />
                </svg>
            }
        });

    html! {
        <div class="capture">
            <video ref={video} autoplay=true muted=true playsinline=true></video>
            { for detection_mark }
            <div class="overlay">
                { for progress }
                if let Some(camera) = &state.camera {
                    <p class="hint">{ camera.clone() }</p>
                }
                if !state.log.is_empty() {
                    <ul class="log">
                        { for state.log.iter().rev().take(4).map(|(level, line)| html! {
                            <li class={ if *level == Level::Warning { "warning" } else { "" } }>{ line.clone() }</li>
                        }) }
                    </ul>
                }
                <button class="danger" onclick={stop} disabled={state.stopping}>
                    { if state.stopping { t.t("capture-stopping") } else { t.t("capture-stop") } }
                </button>
            </div>
            if let Some((id, aim)) = state.aim {
                <div class="modal">
                    <p>{ words::aim(&t, &aim) }</p>
                    <button onclick={let reply_aim = reply_aim.clone(); Callback::from(move |_| reply_aim.emit(id))}>
                        { match aim.reason {
                            AimReason::Position => t.t("capture-start"),
                            _ => t.t("capture-continue"),
                        } }
                    </button>
                </div>
            }
            if let Some((id, question)) = &state.ask {
                <div class="modal">
                    <p>{ words::question(&t, question) }</p>
                    <button onclick={let reply = reply_answer.clone(); let id = *id; Callback::from(move |_| reply.emit((id, Answer::Continue)))}>
                        { match question {
                            Question::RetryOrSkip { .. } => t.t("capture-try-again"),
                            Question::Confirm(_) => t.t("capture-continue"),
                        } }
                    </button>
                    if let Question::RetryOrSkip { index, .. } = question {
                        <button class="secondary" onclick={let reply = reply_answer.clone(); let id = *id; Callback::from(move |_| reply.emit((id, Answer::Skip)))}>
                            { t.t_args("capture-skip-light", &[("index", (*index).into())]) }
                        </button>
                    }
                </div>
            }
            if let Some(outcome @ Outcome::Failed { reason, .. }) = &state.outcome {
                <div class="modal">
                    <p class="error">{ reason.clone() }</p>
                    <button onclick={
                        let (on_done, outcome) = (props.on_done.clone(), outcome.clone());
                        Callback::from(move |_| on_done.emit(outcome.clone()))
                    }>{ t.t("capture-ok") }</button>
                </div>
            }
        </div>
    }
}

async fn reply(id: u64, reply: Reply) {
    let _ = tauri::call::<bool>("capture_reply", json!({ "requestId": id, "reply": reply })).await;
}

/// Starts the capture and answers its requests.
fn start_capture(
    options: Options,
    video: NodeRef,
    state: UseReducerHandle<CaptureState>,
    on_done: Callback<Outcome>,
    t: Translator,
) {
    use std::{cell::RefCell, rc::Rc};
    let camera: Rc<RefCell<Option<camera::Camera>>> = Rc::default();
    let handler_state = state.clone();
    let channel = tauri::capture_channel(move |message| match message {
        CaptureMessage::Event(event) => {
            handler_state.dispatch(CaptureAction::Event(event, now_ms()))
        }
        CaptureMessage::CameraSize { width, height } => {
            handler_state.dispatch(CaptureAction::CameraSize(width, height))
        }
        CaptureMessage::Request { id, request } => match request {
            Request::OpenCamera => {
                let (video, camera, state, t) = (
                    video.clone(),
                    camera.clone(),
                    handler_state.clone(),
                    t.clone(),
                );
                spawn_local(async move {
                    let Some(element) = video.cast::<web_sys::HtmlVideoElement>() else {
                        reply(id, Reply::Camera(Err(t.t("capture-no-video")))).await;
                        return;
                    };
                    let previous = camera.borrow_mut().take();
                    match camera::open(&element, previous.as_ref(), &t).await {
                        Ok((opened, info)) => {
                            *camera.borrow_mut() = Some(opened);
                            state.dispatch(CaptureAction::Camera(info.description.clone()));
                            reply(id, Reply::Camera(Ok(info))).await;
                        }
                        Err(reason) => reply(id, Reply::Camera(Err(reason))).await,
                    }
                });
            }
            Request::TakePicture => {
                let (video, t) = (video.clone(), t.clone());
                spawn_local(async move {
                    let Some(element) = video.cast::<web_sys::HtmlVideoElement>() else {
                        reply(id, Reply::Failed(t.t("capture-no-video"))).await;
                        return;
                    };
                    match camera::grab(&element, &t).await {
                        Ok((data, width, height)) => {
                            let sent = tauri::call::<bool>(
                                "capture_picture",
                                json!({ "requestId": id, "width": width, "height": height, "data": data }),
                            )
                            .await;
                            if let Err(error) = sent {
                                reply(id, Reply::Failed(error)).await;
                            }
                        }
                        Err(reason) => reply(id, Reply::Failed(reason)).await,
                    }
                });
            }
            Request::Aim(aim) => handler_state.dispatch(CaptureAction::Aim(id, aim)),
            Request::Ask(question) => handler_state.dispatch(CaptureAction::Ask(id, question)),
        },
        CaptureMessage::Finished(outcome) => {
            if let Some(open) = camera.borrow_mut().take() {
                open.close();
            }
            handler_state.dispatch(CaptureAction::Finished(outcome.clone()));
            // A failure stays on the screen until the user has read it.
            if !matches!(outcome, Outcome::Failed { .. }) {
                on_done.emit(outcome);
            }
        }
    });
    spawn_local(async move {
        let result = tauri::call_with_channel::<()>(
            "capture_start",
            json!({ "options": options }),
            "onMessage",
            &channel,
        )
        .await;
        if let Err(reason) = result {
            state.dispatch(CaptureAction::Finished(Outcome::Failed {
                reason,
                session: None,
            }));
        }
    });
}

#[derive(Properties, PartialEq)]
struct ResultProps {
    id: String,
    on_go: Callback<Screen>,
}

/// Screen 4: what has been captured, and applying it.
#[function_component(ResultScreen)]
fn result_screen(props: &ResultProps) -> Html {
    use webapi_model::capture::CaptureSessionStatus;
    let t = use_context::<Translator>().unwrap_or_default();
    let status = use_state(|| None::<Result<CaptureSessionStatus, String>>);
    let result = use_state(|| None::<Result<ResultOutcome, String>>);
    let applied = use_state(|| None::<Result<Vec<String>, String>>);
    let busy = use_state(|| false);

    {
        let (status, result) = (status.clone(), result.clone());
        use_effect_with(props.id.clone(), move |id| {
            let id = id.clone();
            spawn_local(async move {
                status.set(Some(
                    tauri::call("session_status", json!({ "id": id })).await,
                ));
                result.set(Some(
                    tauri::call("session_result", json!({ "id": id })).await,
                ));
            });
            || ()
        });
    }

    let apply = {
        let (id, applied, busy, t) = (props.id.clone(), applied.clone(), busy.clone(), t.clone());
        Callback::from(move |_| {
            let (id, applied, busy, t) = (id.clone(), applied.clone(), busy.clone(), t.clone());
            busy.set(true);
            spawn_local(async move {
                let outcome = tauri::call::<webapi_model::capture::ReplacePointsResponse>(
                    "session_apply",
                    json!({ "id": id }),
                )
                .await
                .map(|replaced| words::applied(&t, &replaced));
                applied.set(Some(outcome));
                busy.set(false);
            });
        })
    };
    let back = {
        let on_go = props.on_go.clone();
        Callback::from(move |_| on_go.emit(Screen::Sessions))
    };

    let positions = match &*result {
        None => html! { <p>{ t.t("result-computing") }</p> },
        Some(Err(error)) => html! { <p class="error">{ error.clone() }</p> },
        Some(Ok(ResultOutcome::MissingViews(views))) => html! {
            <p class="error">{ words::missing_views(&t, views) }</p>
        },
        Some(Ok(ResultOutcome::NotAvailable(why))) => html! {
            <p class="error">{ t.t_args("result-not-available", &[("reason", why.into())]) }</p>
        },
        Some(Ok(ResultOutcome::Positions { points, trunk })) => {
            let missing = points.iter().filter(|p| **p == (-1.0, -1.0, -1.0)).count();
            let is_tree =
                matches!(&*status, Some(Ok(status)) if status.kind == CaptureKind::ThreeD);
            // They can be deleted in the web UI.
            let has_pictures = matches!(&*status, Some(Ok(status)) if status.pictures);
            let mark = {
                let (on_go, id) = (props.on_go.clone(), props.id.clone());
                Callback::from(move |_| {
                    on_go.emit(Screen::Trunk {
                        id: id.clone(),
                        view: CaptureView::Front,
                    })
                })
            };
            html! {
                <>
                    <p>{ words::positions_summary(&t, points.len() - missing, missing) }</p>
                    if is_tree {
                        <p>{ words::centered_on(&t, *trunk) }</p>
                    }
                    if is_tree && has_pictures {
                        <button class="secondary" onclick={mark}>{ t.t("result-mark-trunk") }</button>
                    }
                </>
            }
        }
    };
    let title = match &*status {
        Some(Ok(status)) => {
            let date = dates::local(&t, &status.created_at);
            words::capture_title(status.name.as_deref(), date.as_deref(), &status.id)
        }
        _ => props.id.clone(),
    };
    let can_apply = matches!(&*result, Some(Ok(ResultOutcome::Positions { .. }))) && !*busy;

    html! {
        <div class="screen">
            <h1>{ title }</h1>
            {
                match &*status {
                    None => html! { <p>{ t.t("result-reading") }</p> },
                    Some(Err(error)) => html! { <p class="error">{ error.clone() }</p> },
                    Some(Ok(status)) => html! {
                        <ul class="views">
                            { for status.views.iter().map(|view| {
                                let line = words::view_result_line(
                                    &t,
                                    status.light_count,
                                    view.completed.as_ref().map(|c| (c.detected, c.skipped, c.rejected)),
                                );
                                let name = view.view;
                                let id = props.id.clone();
                                let on_go = props.on_go.clone();
                                html! {
                                    <li>
                                        <strong>{ words::view_label(&t, name) }</strong>{ format!(": {line}") }
                                        if view.completed.as_ref().is_some_and(|c| c.pictures) {
                                            <button class="secondary" onclick={Callback::from(move |_| on_go.emit(Screen::Review { id: id.clone(), view: name }))}>
                                                { t.t("result-review") }
                                            </button>
                                        }
                                    </li>
                                }
                            }) }
                        </ul>
                    },
                }
            }
            { positions }
            <button onclick={apply} disabled={!can_apply}>{ t.t("result-apply") }</button>
            if let Some(outcome) = &*applied {
                {
                    match outcome {
                        Ok(lines) => html! { <div class="ok">{ for lines.iter().map(|l| html! { <p>{ l.clone() }</p> }) }</div> },
                        Err(error) => html! { <p class="error">{ error.clone() }</p> },
                    }
                }
            }
            <button class="secondary" onclick={back}>{ t.t("result-back") }</button>
        </div>
    }
}

impl Reducible for CaptureState {
    type Action = CaptureAction;

    fn reduce(self: std::rc::Rc<Self>, action: CaptureAction) -> std::rc::Rc<Self> {
        std::rc::Rc::new(CaptureState::reduce(&self, action))
    }
}
