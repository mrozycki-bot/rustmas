//! The commands of the web view. Errors are strings formatted through the active Fluent locale.

use std::sync::Arc;

use rustmas_capture_driver::{Capture, Options, Stop};
use rustmas_configurator_app_bridge::{
    CameraSource, CaptureMessage, Locale, Outcome, Reply, ResultOutcome, Settings, Translator,
};
use rustmas_webapi_client::capture::{CaptureClient, CaptureClientError};
use tauri::{Manager, State, ipc::Channel};
use tauri_plugin_rustmas_device::{DeviceExt, NativeInfo};
use webapi_model::capture::{
    CaptureErrorDetail, CaptureLightsRequest, CapturePicture, CapturePoint, CaptureSessionList,
    CaptureSessionStatus, CaptureTrunkRequest, CaptureView, CaptureViewDetections,
    ReplacePointsResponse,
};

use crate::{
    rig::{AppRig, Device, Incoming, NativeCamera, Pending},
    settings,
    state::{AppState, Running},
};

type Result<T> = std::result::Result<T, String>;

fn view_name(t: &Translator, view: CaptureView) -> String {
    let key = match view {
        CaptureView::Front => "view-front",
        CaptureView::Right => "view-right",
        CaptureView::Back => "view-back",
        CaptureView::Left => "view-left",
    };
    t.t(key)
}

fn explain_localized(t: &Translator, error: &CaptureClientError) -> String {
    match error {
        CaptureClientError::NoAnswer(detail) => {
            t.t_args("error-no-answer", &[("detail", detail.into())])
        }
        CaptureClientError::Api {
            status: 413,
            message,
            ..
        } => t.t_args("error-api-too-large", &[("message", message.into())]),
        CaptureClientError::Api {
            status,
            detail: Some(CaptureErrorDetail::MissingViews { views }),
            ..
        } => {
            let list = views
                .iter()
                .map(|&v| view_name(t, v))
                .collect::<Vec<_>>()
                .join(", ");
            t.t_args(
                "error-api-missing-views",
                &[
                    ("views", list.into()),
                    ("count", views.len().into()),
                    ("status", (*status).into()),
                ],
            )
        }
        CaptureClientError::Api {
            status, message, ..
        } => t.t_args(
            "error-api",
            &[("message", message.into()), ("status", (*status).into())],
        ),
        CaptureClientError::Unexpected {
            status: 413,
            detail,
        } => t.t_args("error-unexpected-too-large", &[("detail", detail.into())]),
        CaptureClientError::Unexpected { status, detail } if *status < 500 => t.t_args(
            "error-unexpected-client",
            &[("status", (*status).into()), ("detail", detail.into())],
        ),
        CaptureClientError::Unexpected { status, detail } => t.t_args(
            "error-unexpected",
            &[("status", (*status).into()), ("detail", detail.into())],
        ),
        CaptureClientError::InvalidSessionId(id) => {
            t.t_args("error-invalid-session-id", &[("id", id.into())])
        }
    }
}

fn failed(t: &Translator, key: &str, error: &CaptureClientError) -> String {
    let detail = explain_localized(t, error);
    t.t_args(key, &[("detail", detail.into())])
}

fn client(state: &AppState) -> Result<CaptureClient> {
    let t = state.translator();
    let server = state.settings().server;
    if server.is_empty() {
        return Err(t.t("error-no-server"));
    }
    let url = settings::parse_server(&server, &t)?;
    CaptureClient::new(url).map_err(|e| failed(&t, "error-cmd-create-client", &e))
}

/// Resolves the app locale from the OS preferred languages (falling back to the web view's
/// `fallback` tags if the OS did not report any), stores it for core messages, and returns it.
#[tauri::command]
pub async fn system_language(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    fallback: Option<Vec<String>>,
) -> Result<Locale> {
    let handle = app.clone();
    let native =
        tauri::async_runtime::spawn_blocking(move || handle.device().preferred_languages())
            .await
            .ok()
            .and_then(std::result::Result::ok)
            .unwrap_or_default();
    let mut tags = native;
    if let Some(browser) = fallback {
        tags.extend(browser);
    }
    let locale = Locale::negotiate(&tags);
    state.set_locale(&locale);
    Ok(locale)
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
    let t = state.translator();
    client(&state)?
        .list_sessions()
        .await
        .map_err(|e| failed(&t, "error-cmd-list-sessions", &e))
}

#[tauri::command]
pub async fn session_status(
    state: State<'_, AppState>,
    id: String,
) -> Result<CaptureSessionStatus> {
    let t = state.translator();
    client(&state)?
        .session_status(&id)
        .await
        .map_err(|e| failed(&t, "error-cmd-read-session", &e))
}

#[tauri::command]
pub async fn session_delete(state: State<'_, AppState>, id: String) -> Result<()> {
    let t = state.translator();
    client(&state)?
        .delete_session(&id)
        .await
        .map_err(|e| failed(&t, "error-cmd-delete-session", &e))
}

#[tauri::command]
pub async fn session_release(state: State<'_, AppState>, id: String) -> Result<()> {
    let t = state.translator();
    client(&state)?
        .release_session(&id)
        .await
        .map_err(|e| failed(&t, "error-cmd-release-lights", &e))
}

/// The computed positions, or why there are none (422: for example a view is missing).
#[tauri::command]
pub async fn session_result(state: State<'_, AppState>, id: String) -> Result<ResultOutcome> {
    let t = state.translator();
    match client(&state)?.result(&id).await {
        Ok(result) => Ok(ResultOutcome::Positions {
            points: result.points,
            trunk: result.trunk,
        }),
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
        Err(error) => Err(failed(&t, "error-cmd-compute-positions", &error)),
    }
}

/// Makes the result the active points. Applying twice does no harm, so a lost answer is retried.
#[tauri::command]
pub async fn session_apply(
    state: State<'_, AppState>,
    id: String,
) -> Result<ReplacePointsResponse> {
    let t = state.translator();
    let client = client(&state)?;
    let mut attempt = 1;
    loop {
        match client.apply_session(&id).await {
            Err(CaptureClientError::NoAnswer(_)) if attempt < 3 => {
                attempt += 1;
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
            result => return result.map_err(|e| failed(&t, "error-cmd-apply-positions", &e)),
        }
    }
}

#[tauri::command]
pub async fn view_detections(
    state: State<'_, AppState>,
    id: String,
    view: CaptureView,
) -> Result<CaptureViewDetections> {
    let t = state.translator();
    client(&state)?
        .detections(&id, view)
        .await
        .map_err(|e| failed(&t, "error-cmd-read-detections", &e))
}

/// The reference picture without marks, as uploaded: the bytes only. The web view takes
/// the format from them, and the EXIF orientation is applied by its `<img>`.
#[tauri::command]
pub async fn view_reference_raw(
    state: State<'_, AppState>,
    id: String,
    view: CaptureView,
) -> Result<tauri::ipc::Response> {
    let t = state.translator();
    let (_, bytes) = client(&state)?
        .reference_raw(&id, view)
        .await
        .map_err(|e| failed(&t, "error-cmd-read-reference", &e))?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// The on picture of a light, as uploaded, of the reviewed attempt: the bytes only, as for the
/// reference picture.
#[tauri::command]
pub async fn view_light_picture(
    state: State<'_, AppState>,
    id: String,
    view: CaptureView,
    index: usize,
    attempt: u32,
) -> Result<tauri::ipc::Response> {
    let t = state.translator();
    let (_, bytes) = client(&state)?
        .light_picture(&id, view, index, CapturePicture::On, Some(attempt))
        .await
        .map_err(|e| failed(&t, "error-cmd-read-light-picture", &e))?;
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
    let t = state.translator();
    client(&state)?
        .reject_lights(&id, view, &CaptureLightsRequest { lights, attempt })
        .await
        .map_err(|e| failed(&t, "error-cmd-reject-detections", &e))
}

#[tauri::command]
pub async fn view_restore(
    state: State<'_, AppState>,
    id: String,
    view: CaptureView,
    lights: Vec<usize>,
    attempt: Option<u32>,
) -> Result<CaptureViewDetections> {
    let t = state.translator();
    client(&state)?
        .restore_lights(&id, view, &CaptureLightsRequest { lights, attempt })
        .await
        .map_err(|e| failed(&t, "error-cmd-restore-detections", &e))
}

/// Marks the trunk in a view, or removes the mark if `trunk` is `None`.
#[tauri::command]
pub async fn view_trunk(
    state: State<'_, AppState>,
    id: String,
    view: CaptureView,
    trunk: Option<CapturePoint>,
    attempt: Option<u32>,
) -> Result<CaptureViewDetections> {
    let t = state.translator();
    client(&state)?
        .mark_trunk(&id, view, &CaptureTrunkRequest { trunk, attempt })
        .await
        .map_err(|e| failed(&t, "error-cmd-mark-trunk", &e))
}

/// Frees the place for a capture when dropped.
struct FreeSlot(tauri::AppHandle);

impl Drop for FreeSlot {
    fn drop(&mut self) {
        self.0.state::<AppState>().end_capture();
    }
}

fn camera_name(t: &Translator, name: &str) -> String {
    match name {
        "back" => t.t("camera-name-back"),
        "front" => t.t("camera-name-front"),
        other => other.to_owned(),
    }
}

fn lock_name(t: &Translator, name: &str) -> String {
    match name {
        "exposure" => t.t("camera-lock-exposure"),
        "white balance" => t.t("camera-lock-white-balance"),
        "focus" => t.t("camera-lock-focus"),
        other => other.to_owned(),
    }
}

fn native_camera_description(t: &Translator, info: &NativeInfo) -> String {
    let locked: Vec<String> = info.locked.iter().map(|s| lock_name(t, s)).collect();
    let automatic: Vec<String> = info.automatic.iter().map(|s| lock_name(t, s)).collect();
    let name = camera_name(t, &info.name);
    let mut description = t.t_args(
        "camera-desc-native",
        &[
            ("name", name.into()),
            ("width", info.width.into()),
            ("height", info.height.into()),
        ],
    );
    let suffix = match (locked.is_empty(), automatic.is_empty()) {
        (true, _) => t.t("camera-locks-none"),
        (false, true) => t.t_args("camera-locks-all", &[("locked", locked.join(", ").into())]),
        (false, false) => t.t_args(
            "camera-locks-partial",
            &[
                ("locked", locked.join(", ").into()),
                ("automatic", automatic.join(", ").into()),
            ],
        ),
    };
    description.push(' ');
    description.push_str(&suffix);
    description
}

/// Maps structured error codes returned by `tauri-plugin-rustmas-device` into localized messages.
/// Unknown strings (e.g. raw OS errors) are returned unchanged.
fn translate_plugin_error(t: &Translator, code: &str) -> String {
    if let Some(error_code) = code.strip_prefix("camera_error:") {
        return t.t_args("camera-err-device-error", &[("code", error_code.into())]);
    }
    if let Some(seconds) = code.strip_prefix("frame_timeout:") {
        return t.t_args("camera-err-timeout-frame", &[("seconds", seconds.into())]);
    }
    if let Some(detail) = code.strip_prefix("picture_encode_failed:") {
        return t.t_args(
            "camera-err-encode-failed-detail",
            &[("detail", detail.into())],
        );
    }
    let key = match code {
        "camera_permission_denied:android" => "camera-err-permission-android",
        "camera_permission_denied:ios" => "camera-err-permission-ios",
        "no_native_camera_desktop" => "camera-err-no-desktop-native",
        "no_camera" => "camera-err-no-camera",
        "camera_no_stream_config" => "camera-err-no-stream-config",
        "camera_disconnected" => "camera-err-disconnected",
        "camera_did_not_open" => "camera-err-did-not-open",
        "camera_configure_failed" => "camera-err-configure-failed",
        "camera_not_configured" => "camera-err-not-configured",
        "camera_no_usable_size" => "camera-err-no-usable-size",
        "preview_failed" => "camera-err-preview-failed",
        "camera_cannot_be_used" => "camera-err-cannot-use",
        "camera_cannot_deliver_frames" => "camera-err-cannot-deliver-frames",
        "camera_not_open" => "camera-err-not-open",
        "frame_has_no_picture" => "camera-err-frame-no-picture",
        "picture_encode_failed" => "camera-err-encode-failed",
        "camera_closed" => "camera-err-closed",
        "camera_open_failed" => "camera-err-open-failed",
        "no_picture" => "camera-err-no-picture",
        other => return other.to_owned(),
    };
    t.t(key)
}

/// The camera of the device plugin.
struct PhoneCamera {
    app: tauri::AppHandle,
    translator: Translator,
}

impl NativeCamera for PhoneCamera {
    fn open(&self) -> Result<rustmas_capture_driver::CameraInfo> {
        let info = self
            .app
            .device()
            .camera_open()
            .map_err(|e| translate_plugin_error(&self.translator, &e))?;
        let description = native_camera_description(&self.translator, &info);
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
        let shot = self
            .app
            .device()
            .camera_take_picture()
            .map_err(|e| translate_plugin_error(&self.translator, &e))?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(shot.data.trim())
            .map_err(|e| {
                self.translator.t_args(
                    "error-picture-not-base64",
                    &[("detail", e.to_string().into())],
                )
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
    let t = state.translator();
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
            translator: t.clone(),
        })),
        CameraSource::WebView => None,
    };
    let handle = app.clone();
    let rig_translator = t.clone();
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
                rig_translator,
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
            t.t_args(
                "error-cannot-start-capture",
                &[("detail", e.to_string().into())],
            )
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
    let t = state.translator();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .map_err(|e| {
            t.t_args(
                "error-picture-not-base64",
                &[("detail", e.to_string().into())],
            )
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
        let en = Translator::default();
        let pl = Translator::new(&Locale::from_code("pl"));
        let info = NativeInfo {
            width: 1920,
            height: 1080,
            locked: vec!["exposure".to_owned(), "white balance".to_owned()],
            automatic: vec!["focus".to_owned()],
            name: "back".to_owned(),
        };
        assert_eq!(
            native_camera_description(&en, &info),
            "1920×1080 (back) · locked: exposure, white balance · auto: focus"
        );
        assert_eq!(
            native_camera_description(&pl, &info),
            "1920×1080 (tylny) · zablokowane: ekspozycja, balans bieli · auto: ostrość"
        );
    }

    #[test]
    fn polish_api_errors_keep_http_status_marker() {
        let pl = Translator::new(&Locale::from_code("pl"));
        let error = CaptureClientError::Api {
            status: 409,
            message: "outdated".to_owned(),
            detail: None,
        };
        assert!(explain_localized(&pl, &error).contains("HTTP 409"));

        let missing = CaptureClientError::Api {
            status: 422,
            message: "missing completed views: right, back, left".to_owned(),
            detail: Some(CaptureErrorDetail::MissingViews {
                views: vec![CaptureView::Right, CaptureView::Back, CaptureView::Left],
            }),
        };
        assert_eq!(
            explain_localized(&pl, &missing),
            "brakuje ukończonych widoków: prawa strona, tył, lewa strona (HTTP 422)"
        );
    }

    #[test]
    fn plugin_error_codes_are_translated() {
        let en = Translator::default();
        let pl = Translator::new(&Locale::from_code("pl"));
        assert_eq!(
            translate_plugin_error(&en, "frame_timeout:5"),
            "the next frame took more than 5 seconds"
        );
        assert_eq!(
            translate_plugin_error(&pl, "frame_timeout:5"),
            "oczekiwanie na kolejną klatkę przekroczyło 5 s"
        );
        assert!(
            translate_plugin_error(&pl, "camera_permission_denied:ios")
                .contains("Konfigurator Rustmas")
        );
        assert_eq!(
            translate_plugin_error(&pl, "unexpected OS message"),
            "unexpected OS message"
        );
    }
}
