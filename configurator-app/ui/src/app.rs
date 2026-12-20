//! The screens. Their state is a plain enum in the root component; no router is needed.

use rustmas_configurator_app_bridge::{
    CameraSource, CaptureMessage, Lang, Outcome, Reply, Request, ResultOutcome, Settings,
    driver::{AimReason, Answer, Level, Options, Question},
};
use serde_json::json;
use wasm_bindgen::{JsCast, closure::Closure};
use wasm_bindgen_futures::spawn_local;
use web_sys::VisibilityState;
use webapi_model::capture::{CaptureSessionList, CaptureView};
use yew::prelude::*;

use crate::{
    camera,
    capture::{CaptureAction, CaptureState},
    review::Review,
    sessions::Sessions,
    tauri, words,
};

#[derive(Clone, PartialEq)]
pub enum Screen {
    Server,
    Sessions,
    Capture(Options),
    Result { id: String },
    Review { id: String, view: CaptureView },
}

fn browser_lang() -> Lang {
    let Some(window) = web_sys::window() else {
        return Lang::default();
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
    Lang::from_languages(&tags)
}

fn apply_document_lang(lang: Lang) {
    if let Some(document) = web_sys::window().and_then(|w| w.document()) {
        document.set_title(words::app_title(lang));
        if let Some(root) = document.document_element() {
            let _ = root.set_attribute("lang", lang.code());
        }
    }
}

fn sync_system_language(lang: UseStateHandle<Lang>) {
    let fallback = browser_lang();
    spawn_local(async move {
        if let Ok(resolved) =
            tauri::call::<Lang>("system_language", json!({ "fallback": fallback })).await
        {
            lang.set(resolved);
        }
    });
}

#[function_component(App)]
pub fn app() -> Html {
    let lang = use_state(browser_lang);
    let screen = use_state(|| Screen::Server);
    let list = use_state(|| None::<CaptureSessionList>);

    use_effect_with(*lang, |current| {
        apply_document_lang(*current);
        || ()
    });

    // Resolve the OS language from the native core/plugin, and re-check if the OS language
    // changes or the app returns from the background.
    {
        let lang = lang.clone();
        use_effect_with((), move |()| {
            sync_system_language(lang.clone());
            let window = web_sys::window();
            let document = window.as_ref().and_then(web_sys::Window::document);

            let on_lang_change = {
                let lang = lang.clone();
                Closure::<dyn FnMut()>::new(move || {
                    lang.set(browser_lang());
                    sync_system_language(lang.clone());
                })
            };
            if let Some(window) = &window {
                let _ = window.add_event_listener_with_callback(
                    "languagechange",
                    on_lang_change.as_ref().unchecked_ref(),
                );
            }

            let on_visibility = {
                let lang = lang.clone();
                let document = document.clone();
                Closure::<dyn FnMut()>::new(move || {
                    if document
                        .as_ref()
                        .is_some_and(|d| d.visibility_state() == VisibilityState::Visible)
                    {
                        sync_system_language(lang.clone());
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
        <ContextProvider<Lang> context={*lang}>
            <main>
                {
                    match (*screen).clone() {
                        Screen::Server => html! { <Server on_connected={connected} /> },
                        Screen::Sessions => html! {
                            <Sessions
                                list={(*list).clone().unwrap_or(CaptureSessionList { sessions: Vec::new() })}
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
                    }
                }
            </main>
        </ContextProvider<Lang>>
    }
}

#[derive(Properties, PartialEq)]
struct ServerProps {
    on_connected: Callback<CaptureSessionList>,
}

/// Screen 1: where the backend is.
#[function_component(Server)]
fn server(props: &ServerProps) -> Html {
    let lang = use_context::<Lang>().unwrap_or_default();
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
        Callback::from(move |event: SubmitEvent| {
            event.prevent_default();
            let (server, settle, native) = ((*server).clone(), (*settle).clone(), *native);
            let (busy, error, on_connected) = (busy.clone(), error.clone(), on_connected.clone());
            busy.set(true);
            error.set(None);
            spawn_local(async move {
                let result = connect(server, settle, native, lang).await;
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
            <h1>{ words::app_title(lang) }</h1>
            <p>{ match lang {
                Lang::En => "Captures the positions of the lights with this phone's camera. Connect to the Rustmas backend, which has to be reachable from the phone.",
                Lang::Pl => "Wyznacza położenie lampek za pomocą aparatu w telefonie. Połącz się z serwerem Rustmas, który musi być dostępny z tego telefonu.",
            } }</p>
            <label>{ match lang { Lang::En => "Address of the backend", Lang::Pl => "Adres serwera" } }
                <input type="text" inputmode="url" spellcheck="false" autocapitalize="none" autocomplete="off"
                    placeholder="http://192.168.1.10:8081/" value={(*server).clone()} oninput={on_server} />
            </label>
            <label>{ match lang {
                Lang::En => "Wait after setting the lights (milliseconds)",
                Lang::Pl => "Czas oczekiwania po zmianie lampek (milisekundy)",
            } }
                <input type="number" min="0" max="10000" value={(*settle).clone()} oninput={on_settle} />
            </label>
            <p class="hint">{ match lang {
                Lang::En => "Raise it if the pictures lag behind the lights.",
                Lang::Pl => "Zwiększ tę wartość, jeśli zdjęcia nie nadążają za zmianą lampek.",
            } }</p>
            <label>
                <input type="checkbox" checked={*native}
                    onchange={let native = native.clone(); Callback::from(move |e: Event| {
                        native.set(e.target_dyn_into::<web_sys::HtmlInputElement>().is_some_and(|i| i.checked()))
                    })} />
                { match lang {
                    Lang::En => " Use the native camera (locks exposure, white balance and focus where the phone allows)",
                    Lang::Pl => " Użyj natywnego aparatu (blokuje ekspozycję, balans bieli i ostrość, jeśli telefon na to pozwala)",
                } }
            </label>
            <p class="hint">{ match lang {
                Lang::En => "If the pictures are poor or the lights are not found, try the other camera.",
                Lang::Pl => "Jeśli zdjęcia są słabe lub lampki nie są wykrywane, spróbuj drugiego aparatu.",
            } }</p>
            <button type="submit" disabled={*busy}>{ match (lang, *busy) {
                (Lang::En, true) => "Connecting...",
                (Lang::En, false) => "Connect",
                (Lang::Pl, true) => "Łączenie...",
                (Lang::Pl, false) => "Połącz",
            } }</button>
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
    lang: Lang,
) -> Result<CaptureSessionList, String> {
    let settle_ms: u64 = settle.trim().parse().map_err(|_| {
        match lang {
            Lang::En => "the wait is a number of milliseconds",
            Lang::Pl => "czas oczekiwania musi być liczbą milisekund",
        }
        .to_owned()
    })?;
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
                match lang {
                    Lang::En => format!(
                        "{error}. The app has no permission to reach the local network: allow it \
                         in the settings of the phone"
                    ),
                    Lang::Pl => format!(
                        "{error}. Aplikacja nie ma uprawnień do sieci lokalnej: włącz je w \
                         ustawieniach telefonu"
                    ),
                }
            }
        })
}

#[derive(Properties, PartialEq)]
struct CaptureProps {
    options: Options,
    on_done: Callback<Outcome>,
}

/// Screen 3: the camera preview, and the capture.
#[function_component(CaptureScreen)]
fn capture_screen(props: &CaptureProps) -> Html {
    let lang = use_context::<Lang>().unwrap_or_default();
    let state = use_reducer(|| CaptureState::with_lang(lang));
    let video = use_node_ref();

    {
        let state = state.clone();
        use_effect_with(lang, move |current| {
            state.dispatch(CaptureAction::Lang(*current));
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
        use_effect_with((), move |()| {
            start_capture(options, video, state, on_done, lang);
            || ()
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

    let progress = state.progress.map(|(view, done, total, found)| {
        let percent = (done * 100).checked_div(total).unwrap_or(0);
        html! {
            <div class="progress">
                <div class="bar"><div class="fill" style={format!("width: {percent}%")}></div></div>
                <span>{ words::progress_line(lang, view, done, total, found) }</span>
            </div>
        }
    });

    html! {
        <div class="capture">
            <video ref={video} autoplay=true muted=true playsinline=true></video>
            <div class="overlay">
                { for progress }
                if let Some(detection) = &state.last_detection {
                    <p class="detection">{ words::detection_line(lang, detection.index, detection.x, detection.y, detection.confidence) }</p>
                }
                if let Some(camera) = &state.camera {
                    <p class="hint">{ camera.clone() }</p>
                }
                <ul class="log">
                    { for state.log.iter().rev().take(6).map(|(level, line)| html! {
                        <li class={ if *level == Level::Warning { "warning" } else { "" } }>{ line.clone() }</li>
                    }) }
                </ul>
                <button class="danger" onclick={stop} disabled={state.stopping}>
                    { match (lang, state.stopping) {
                        (Lang::En, true) => "Stopping...",
                        (Lang::En, false) => "Stop",
                        (Lang::Pl, true) => "Zatrzymywanie...",
                        (Lang::Pl, false) => "Zatrzymaj",
                    } }
                </button>
            </div>
            if let Some((id, aim)) = state.aim {
                <div class="modal">
                    <p>{ words::aim(lang, &aim) }</p>
                    <button onclick={let reply_aim = reply_aim.clone(); Callback::from(move |_| reply_aim.emit(id))}>
                        { match (lang, aim.reason) {
                            (Lang::En, AimReason::Position) => "Start",
                            (Lang::En, _) => "Continue",
                            (Lang::Pl, AimReason::Position) => "Start",
                            (Lang::Pl, _) => "Kontynuuj",
                        } }
                    </button>
                </div>
            }
            if let Some((id, question)) = &state.ask {
                <div class="modal">
                    <p>{ words::question(lang, question) }</p>
                    <button onclick={let reply = reply_answer.clone(); let id = *id; Callback::from(move |_| reply.emit((id, Answer::Continue)))}>
                        { match (lang, question) {
                            (Lang::En, Question::RetryOrSkip { .. }) => "Try again",
                            (Lang::En, Question::Confirm(_)) => "Continue",
                            (Lang::Pl, Question::RetryOrSkip { .. }) => "Spróbuj ponownie",
                            (Lang::Pl, Question::Confirm(_)) => "Kontynuuj",
                        } }
                    </button>
                    if let Question::RetryOrSkip { index, .. } = question {
                        <button class="secondary" onclick={let reply = reply_answer.clone(); let id = *id; Callback::from(move |_| reply.emit((id, Answer::Skip)))}>
                            { match lang {
                                Lang::En => format!("Skip light {index}"),
                                Lang::Pl => format!("Pomiń lampkę {index}"),
                            } }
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
                    }>{"OK"}</button>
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
    lang: Lang,
) {
    use std::{cell::RefCell, rc::Rc};
    let camera: Rc<RefCell<Option<camera::Camera>>> = Rc::default();
    let handler_state = state.clone();
    let no_video = match lang {
        Lang::En => "there is no video element",
        Lang::Pl => "brak elementu wideo",
    };
    let channel = tauri::capture_channel(move |message| match message {
        CaptureMessage::Event(event) => handler_state.dispatch(CaptureAction::Event(event)),
        CaptureMessage::Request { id, request } => match request {
            Request::OpenCamera => {
                let (video, camera, state) = (video.clone(), camera.clone(), handler_state.clone());
                spawn_local(async move {
                    let Some(element) = video.cast::<web_sys::HtmlVideoElement>() else {
                        reply(id, Reply::Camera(Err(no_video.to_owned()))).await;
                        return;
                    };
                    let previous = camera.borrow_mut().take();
                    match camera::open(&element, previous.as_ref(), lang).await {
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
                let video = video.clone();
                spawn_local(async move {
                    let Some(element) = video.cast::<web_sys::HtmlVideoElement>() else {
                        reply(id, Reply::Failed(no_video.to_owned())).await;
                        return;
                    };
                    match camera::grab(&element, lang).await {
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
    let lang = use_context::<Lang>().unwrap_or_default();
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
        let (id, applied, busy) = (props.id.clone(), applied.clone(), busy.clone());
        Callback::from(move |_| {
            let (id, applied, busy) = (id.clone(), applied.clone(), busy.clone());
            busy.set(true);
            spawn_local(async move {
                let outcome = tauri::call::<webapi_model::capture::ReplacePointsResponse>(
                    "session_apply",
                    json!({ "id": id }),
                )
                .await
                .map(|replaced| words::applied(lang, &replaced));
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
        None => {
            html! { <p>{ match lang { Lang::En => "Computing the positions...", Lang::Pl => "Obliczanie pozycji..." } }</p> }
        }
        Some(Err(error)) => html! { <p class="error">{ error.clone() }</p> },
        Some(Ok(ResultOutcome::MissingViews(views))) => html! {
            <p class="error">{ words::missing_views(lang, views) }</p>
        },
        Some(Ok(ResultOutcome::NotAvailable(why))) => html! {
            <p class="error">{ match lang {
                Lang::En => format!("The positions cannot be computed yet: {why}"),
                Lang::Pl => format!("Nie można jeszcze obliczyć pozycji: {why}"),
            } }</p>
        },
        Some(Ok(ResultOutcome::Positions(points))) => {
            let missing = points.iter().filter(|p| **p == (-1.0, -1.0, -1.0)).count();
            html! {
                <p>{ words::positions_summary(lang, points.len() - missing, missing) }</p>
            }
        }
    };
    let can_apply = matches!(&*result, Some(Ok(ResultOutcome::Positions(_)))) && !*busy;

    html! {
        <div class="screen">
            <h1>{ match lang {
                Lang::En => format!("Session {}", props.id),
                Lang::Pl => format!("Sesja {}", props.id),
            } }</h1>
            {
                match &*status {
                    None => html! { <p>{ match lang { Lang::En => "Reading the session...", Lang::Pl => "Wczytywanie sesji..." } }</p> },
                    Some(Err(error)) => html! { <p class="error">{ error.clone() }</p> },
                    Some(Ok(status)) => html! {
                        <ul class="views">
                            { for status.views.iter().map(|view| {
                                let line = words::view_result_line(
                                    lang,
                                    status.light_count,
                                    view.completed.as_ref().map(|c| (c.detected, c.skipped, c.rejected)),
                                );
                                let name = view.view;
                                let id = props.id.clone();
                                let on_go = props.on_go.clone();
                                html! {
                                    <li>
                                        <strong>{ words::view_label(lang, name) }</strong>{ format!(": {line}") }
                                        if view.completed.is_some() {
                                            <button class="secondary" onclick={Callback::from(move |_| on_go.emit(Screen::Review { id: id.clone(), view: name }))}>
                                                { match lang { Lang::En => "Review", Lang::Pl => "Przejrzyj" } }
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
            <button onclick={apply} disabled={!can_apply}>
                { match lang {
                    Lang::En => "Apply: make these the active points",
                    Lang::Pl => "Zastosuj: ustaw jako aktywne punkty",
                } }
            </button>
            if let Some(outcome) = &*applied {
                {
                    match outcome {
                        Ok(lines) => html! { <div class="ok">{ for lines.iter().map(|l| html! { <p>{ l.clone() }</p> }) }</div> },
                        Err(error) => html! { <p class="error">{ error.clone() }</p> },
                    }
                }
            }
            <button class="secondary" onclick={back}>
                { match lang { Lang::En => "Back to the sessions", Lang::Pl => "Powrót do sesji" } }
            </button>
        </div>
    }
}

impl Reducible for CaptureState {
    type Action = CaptureAction;

    fn reduce(self: std::rc::Rc<Self>, action: CaptureAction) -> std::rc::Rc<Self> {
        std::rc::Rc::new(CaptureState::reduce(&self, action))
    }
}
