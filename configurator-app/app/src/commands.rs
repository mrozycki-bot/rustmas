//! The commands of the web view. Errors are strings, with the client's explanation.

use std::sync::Arc;

use rustmas_capture_driver::{Capture, Options, Stop, explain};
use rustmas_configurator_app_bridge::{
    CameraSource, CaptureMessage, Lang, Outcome, Reply, ResultOutcome, Settings,
};
use rustmas_webapi_client::capture::{CaptureClient, CaptureClientError};
use tauri::{Manager, State, ipc::Channel};
use tauri_plugin_rustmas_device::{DeviceExt, NativeInfo};
use webapi_model::capture::{
    CaptureErrorDetail, CaptureLightsRequest, CaptureSessionList, CaptureSessionStatus,
    CaptureView, CaptureViewDetections, ReplacePointsResponse,
};

use crate::{
    rig::{AppRig, Device, Incoming, NativeCamera, Pending},
    settings,
    state::{AppState, Running},
};

type Result<T> = std::result::Result<T, String>;

fn explain_localized(lang: Lang, error: &CaptureClientError) -> String {
    match lang {
        Lang::En => explain(error),
        Lang::Pl => match error {
            CaptureClientError::NoAnswer(detail) => format!("brak odpowiedzi od serwera: {detail}"),
            CaptureClientError::Api {
                status: 413,
                message,
                ..
            } => format!(
                "{message} (HTTP 413). Odwrotne proxy przed serwerem może wymagać większego \
                 limitu rozmiaru żądania (dla nginx: client_max_body_size 15m)"
            ),
            CaptureClientError::Api {
                status,
                detail: Some(CaptureErrorDetail::MissingViews { views }),
                ..
            } => {
                let list = views
                    .iter()
                    .map(|view| match view {
                        CaptureView::Front => "przód",
                        CaptureView::Right => "prawa strona",
                        CaptureView::Back => "tył",
                        CaptureView::Left => "lewa strona",
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let label = if views.len() == 1 {
                    "brakuje ukończonego widoku"
                } else {
                    "brakuje ukończonych widoków"
                };
                format!("{label}: {list} (HTTP {status})")
            }
            CaptureClientError::Api {
                status, message, ..
            } => format!("{message} (HTTP {status})"),
            CaptureClientError::Unexpected {
                status: 413,
                detail,
            } => format!(
                "nieoczekiwana odpowiedź (HTTP 413): {detail}. Odwrotne proxy przed serwerem może \
                 wymagać większego limitu rozmiaru żądania (dla nginx: client_max_body_size 15m)"
            ),
            CaptureClientError::Unexpected { status, detail } if *status < 500 => format!(
                "nieoczekiwana odpowiedź (HTTP {status}): {detail}. Sprawdź, czy adres serwera \
                 wskazuje na serwer Rustmas"
            ),
            CaptureClientError::Unexpected { status, detail } => {
                format!("nieoczekiwana odpowiedź (HTTP {status}): {detail}")
            }
            CaptureClientError::InvalidSessionId(id) => {
                format!("{id:?} nie jest identyfikatorem sesji")
            }
        },
    }
}

fn failed(lang: Lang, en: &str, pl: &str, error: &CaptureClientError) -> String {
    let detail = explain_localized(lang, error);
    match lang {
        Lang::En => format!("cannot {en}: {detail}"),
        Lang::Pl => format!("nie można {pl}: {detail}"),
    }
}

fn client(state: &AppState) -> Result<CaptureClient> {
    let lang = state.lang();
    let server = state.settings().server;
    if server.is_empty() {
        return Err(match lang {
            Lang::En => "there is no server address yet",
            Lang::Pl => "nie podano jeszcze adresu serwera",
        }
        .to_owned());
    }
    let url = settings::parse_server(&server, lang)?;
    CaptureClient::new(url).map_err(|e| failed(lang, "create the client", "utworzyć klienta", &e))
}

/// Resolves the app language from the OS preferred languages (falling back to the web view's
/// `fallback` if the OS did not report any), stores it for core messages, and returns it.
#[tauri::command]
pub async fn system_language(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    fallback: Option<Lang>,
) -> Result<Lang> {
    let handle = app.clone();
    let native =
        tauri::async_runtime::spawn_blocking(move || handle.device().preferred_languages())
            .await
            .ok()
            .and_then(std::result::Result::ok)
            .unwrap_or_default();
    let lang = if native.is_empty() {
        fallback.unwrap_or_default()
    } else {
        Lang::from_languages(&native)
    };
    state.set_lang(lang);
    Ok(lang)
}

#[tauri::command]
pub fn settings_get(state: State<'_, AppState>) -> Settings {
    state.settings()
}

#[tauri::command]
pub fn settings_set(state: State<'_, AppState>, settings: Settings) -> Result<Settings> {
    state.set_settings(settings)
}

/// Asks for the permission to reach the local network, if the system wants one. Call it before
/// the first request to the backend.
#[tauri::command]
pub async fn local_network_permission(app: tauri::AppHandle) -> Result<bool> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || handle.device().request_local_network())
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn sessions_list(state: State<'_, AppState>) -> Result<CaptureSessionList> {
    let lang = state.lang();
    client(&state)?
        .list_sessions()
        .await
        .map_err(|e| failed(lang, "list the sessions", "pobrać listy sesji", &e))
}

#[tauri::command]
pub async fn session_status(
    state: State<'_, AppState>,
    id: String,
) -> Result<CaptureSessionStatus> {
    let lang = state.lang();
    client(&state)?
        .session_status(&id)
        .await
        .map_err(|e| failed(lang, "read the session", "odczytać sesji", &e))
}

#[tauri::command]
pub async fn session_delete(state: State<'_, AppState>, id: String) -> Result<()> {
    let lang = state.lang();
    client(&state)?
        .delete_session(&id)
        .await
        .map_err(|e| failed(lang, "delete the session", "usunąć sesji", &e))
}

#[tauri::command]
pub async fn session_release(state: State<'_, AppState>, id: String) -> Result<()> {
    let lang = state.lang();
    client(&state)?
        .release_session(&id)
        .await
        .map_err(|e| failed(lang, "release the lights", "zwolnić lampek", &e))
}

/// The computed positions, or why there are none (422: for example a view is missing).
#[tauri::command]
pub async fn session_result(state: State<'_, AppState>, id: String) -> Result<ResultOutcome> {
    let lang = state.lang();
    match client(&state)?.result(&id).await {
        Ok(result) => Ok(ResultOutcome::Positions(result.points)),
        Err(CaptureClientError::Api {
            status: 422,
            detail: Some(CaptureErrorDetail::MissingViews { views }),
            ..
        }) => Ok(ResultOutcome::MissingViews(views)),
        Err(CaptureClientError::Api {
            status: 422,
            message,
            ..
        }) => Ok(ResultOutcome::NotAvailable(message)),
        Err(error) => Err(failed(
            lang,
            "compute the positions",
            "obliczyć pozycji",
            &error,
        )),
    }
}

/// Makes the result the active points. Applying twice does no harm, so a lost answer is retried.
#[tauri::command]
pub async fn session_apply(
    state: State<'_, AppState>,
    id: String,
) -> Result<ReplacePointsResponse> {
    let lang = state.lang();
    let client = client(&state)?;
    let mut attempt = 1;
    loop {
        match client.apply_session(&id).await {
            Err(CaptureClientError::NoAnswer(_)) if attempt < 3 => {
                attempt += 1;
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
            result => {
                return result
                    .map_err(|e| failed(lang, "apply the positions", "zastosować pozycji", &e));
            }
        }
    }
}

#[tauri::command]
pub async fn view_detections(
    state: State<'_, AppState>,
    id: String,
    view: CaptureView,
) -> Result<CaptureViewDetections> {
    let lang = state.lang();
    client(&state)?
        .detections(&id, view)
        .await
        .map_err(|e| failed(lang, "read the detections", "odczytać wykryć", &e))
}

/// The reference picture without marks, as uploaded: the bytes only. The web view takes
/// the format from them, and the EXIF orientation is applied by its `<img>`.
#[tauri::command]
pub async fn view_reference_raw(
    state: State<'_, AppState>,
    id: String,
    view: CaptureView,
) -> Result<tauri::ipc::Response> {
    let lang = state.lang();
    let (_, bytes) = client(&state)?
        .reference_raw(&id, view)
        .await
        .map_err(|e| {
            failed(
                lang,
                "read the reference picture",
                "odczytać zdjęcia referencyjnego",
                &e,
            )
        })?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
pub async fn view_reject(
    state: State<'_, AppState>,
    id: String,
    view: CaptureView,
    lights: Vec<usize>,
    attempt: Option<u32>,
) -> Result<CaptureViewDetections> {
    let lang = state.lang();
    client(&state)?
        .reject_lights(&id, view, &CaptureLightsRequest { lights, attempt })
        .await
        .map_err(|e| failed(lang, "reject the detections", "odrzucić wykryć", &e))
}

#[tauri::command]
pub async fn view_restore(
    state: State<'_, AppState>,
    id: String,
    view: CaptureView,
    lights: Vec<usize>,
    attempt: Option<u32>,
) -> Result<CaptureViewDetections> {
    let lang = state.lang();
    client(&state)?
        .restore_lights(&id, view, &CaptureLightsRequest { lights, attempt })
        .await
        .map_err(|e| failed(lang, "restore the detections", "przywrócić wykryć", &e))
}

/// Frees the place for a capture when dropped.
struct FreeSlot(tauri::AppHandle);

impl Drop for FreeSlot {
    fn drop(&mut self) {
        self.0.state::<AppState>().end_capture();
    }
}

fn camera_name(lang: Lang, name: &str) -> &str {
    match (lang, name) {
        (Lang::Pl, "back") => "tylny",
        (Lang::Pl, "front") => "przedni",
        _ => name,
    }
}

fn lock_name(lang: Lang, name: &str) -> &str {
    match (lang, name) {
        (Lang::Pl, "exposure") => "ekspozycja",
        (Lang::Pl, "white balance") => "balans bieli",
        (Lang::Pl, "focus") => "ostrość",
        _ => name,
    }
}

fn native_camera_description(lang: Lang, info: &NativeInfo) -> String {
    let locked: Vec<&str> = info
        .locked
        .iter()
        .map(|s| lock_name(lang, s.as_str()))
        .collect();
    let automatic: Vec<&str> = info
        .automatic
        .iter()
        .map(|s| lock_name(lang, s.as_str()))
        .collect();
    let name = camera_name(lang, &info.name);
    let mut description = match lang {
        Lang::En => format!(
            "The camera ({name}) delivers {}x{} pictures",
            info.width, info.height
        ),
        Lang::Pl => format!(
            "Aparat ({name}) dostarcza zdjęcia {}x{}",
            info.width, info.height
        ),
    };
    description.push_str(&match (locked.is_empty(), automatic.is_empty(), lang) {
        (true, _, Lang::En) => {
            ". Nothing could be locked: exposure, white balance and focus are automatic".to_owned()
        }
        (true, _, Lang::Pl) => {
            ". Niczego nie udało się zablokować: ekspozycja, balans bieli i ostrość są automatyczne"
                .to_owned()
        }
        (false, true, Lang::En) => format!(". Locked: {}", locked.join(", ")),
        (false, true, Lang::Pl) => format!(". Zablokowane: {}", locked.join(", ")),
        (false, false, Lang::En) => format!(
            ". Locked: {}. Automatic: {}",
            locked.join(", "),
            automatic.join(", ")
        ),
        (false, false, Lang::Pl) => format!(
            ". Zablokowane: {}. Automatyczne: {}",
            locked.join(", "),
            automatic.join(", ")
        ),
    });
    description
}

/// The camera of the device plugin.
struct PhoneCamera {
    app: tauri::AppHandle,
    lang: Lang,
}

impl NativeCamera for PhoneCamera {
    fn open(&self) -> Result<rustmas_capture_driver::CameraInfo> {
        let info = self.app.device().camera_open()?;
        let description = native_camera_description(self.lang, &info);
        Ok(rustmas_capture_driver::CameraInfo {
            description,
            size: (
                i32::try_from(info.width).map_err(|e| e.to_string())?,
                i32::try_from(info.height).map_err(|e| e.to_string())?,
            ),
        })
    }

    fn take(&self) -> Result<(Vec<u8>, u32, u32)> {
        use base64::Engine;
        let shot = self.app.device().camera_take_picture()?;
        let lang = self.lang;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(shot.data.trim())
            .map_err(|e| match lang {
                Lang::En => format!("the picture is not base64: {e}"),
                Lang::Pl => format!("zdjęcie nie jest zakodowane w base64: {e}"),
            })?;
        Ok((bytes, shot.width, shot.height))
    }

    fn close(&self) {
        let _ = self.app.device().camera_close();
    }
}

struct PhoneDevice(tauri::AppHandle);

impl Device for PhoneDevice {
    fn keep_screen_on(&self, on: bool) {
        // Not being able to is no reason to stop.
        let _ = self.0.device().keep_screen_on(on);
    }

    fn lock_orientation(&self, lock: bool) {
        let _ = self.0.device().lock_orientation(lock);
    }
}

/// Starts a capture, which reports through `on_message` until [`Outcome`]. At most one runs.
#[tauri::command]
pub fn capture_start(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    options: Options,
    on_message: Channel<CaptureMessage>,
) -> Result<()> {
    let lang = state.lang();
    let client = client(&state)?;
    let pending = Arc::new(Pending::default());
    let (cancel_sender, cancel) = rustmas_capture_driver::Cancel::manual();
    state.begin_capture(Running {
        cancel: cancel_sender,
        pending: pending.clone(),
    })?;
    let native: Option<std::sync::Arc<dyn NativeCamera>> = match state.settings().camera {
        CameraSource::Native => Some(std::sync::Arc::new(PhoneCamera {
            app: app.clone(),
            lang,
        })),
        CameraSource::WebView => None,
    };
    let handle = app.clone();
    // On a thread of its own, with a runtime which needs no `Send` futures: the driver's futures
    // are not provably `Send` (they use `AsyncFn` closures), and need not be.
    std::thread::Builder::new()
        .name("capture".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime can be built");
            // Whatever happens, even a panic, the next capture can start.
            let _free = FreeSlot(handle.clone());
            // Built here, not in the command: it calls the plugin, which on iOS answers on the
            // main thread. This command runs there, so waiting for the answer in it would hang
            // the app for good.
            let rig = AppRig::new(
                on_message,
                pending,
                PhoneDevice(handle.clone()),
                native,
                lang,
            );
            runtime.block_on(async move {
                let mut capture = Capture::new(client, rig, cancel, options);
                let result = capture.run().await;
                let session = capture.session().map(str::to_owned);
                let outcome = match result {
                    Ok(session) => Outcome::Complete { session },
                    Err(Stop::Interrupted) => Outcome::Stopped { session },
                    Err(Stop::Failed(reason)) => Outcome::Failed { reason, session },
                };
                // The lights have been released by `run`. The slot is freed before the web view
                // is told, so that it can start the next capture at once.
                handle.state::<AppState>().end_capture();
                capture.rig().finish(outcome);
            });
        })
        .map_err(|e| {
            state.end_capture();
            match lang {
                Lang::En => format!("cannot start the capture: {e}"),
                Lang::Pl => format!("nie można rozpocząć nagrywania: {e}"),
            }
        })?;
    Ok(())
}

/// The answer to a request of the running capture.
#[tauri::command]
pub fn capture_reply(state: State<'_, AppState>, request_id: u64, reply: Reply) -> bool {
    state.deliver(request_id, Incoming::Reply(reply))
}

/// A picture for a request of the running capture: a JPEG as base64 (Android cannot pass raw
/// bytes to a command), and the size which the web view says it has.
#[tauri::command]
pub fn capture_picture(
    state: State<'_, AppState>,
    request_id: u64,
    width: u32,
    height: u32,
    data: String,
) -> Result<bool> {
    use base64::Engine;
    let lang = state.lang();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .map_err(|e| match lang {
            Lang::En => format!("the picture is not base64: {e}"),
            Lang::Pl => format!("zdjęcie nie jest zakodowane w base64: {e}"),
        })?;
    Ok(state.deliver(
        request_id,
        Incoming::Picture {
            bytes,
            width,
            height,
        },
    ))
}

/// Stops the running capture, which releases the lights.
#[tauri::command]
pub fn capture_cancel(state: State<'_, AppState>) {
    state.cancel_capture();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_camera_description_is_localized() {
        let info = NativeInfo {
            width: 1920,
            height: 1080,
            locked: vec!["exposure".to_owned(), "white balance".to_owned()],
            automatic: vec!["focus".to_owned()],
            name: "back".to_owned(),
        };
        assert_eq!(
            native_camera_description(Lang::En, &info),
            "The camera (back) delivers 1920x1080 pictures. Locked: exposure, white balance. \
             Automatic: focus"
        );
        assert_eq!(
            native_camera_description(Lang::Pl, &info),
            "Aparat (tylny) dostarcza zdjęcia 1920x1080. Zablokowane: ekspozycja, balans bieli. \
             Automatyczne: ostrość"
        );
    }

    #[test]
    fn polish_api_errors_keep_http_status_marker() {
        let error = CaptureClientError::Api {
            status: 409,
            message: "outdated".to_owned(),
            detail: None,
        };
        assert!(explain_localized(Lang::Pl, &error).contains("HTTP 409"));

        let missing = CaptureClientError::Api {
            status: 422,
            message: "missing completed views: right, back, left".to_owned(),
            detail: Some(CaptureErrorDetail::MissingViews {
                views: vec![CaptureView::Right, CaptureView::Back, CaptureView::Left],
            }),
        };
        assert_eq!(
            explain_localized(Lang::Pl, &missing),
            "brakuje ukończonych widoków: prawa strona, tył, lewa strona (HTTP 422)"
        );
    }
}
