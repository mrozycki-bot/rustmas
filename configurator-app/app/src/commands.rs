//! The commands of the web view. Errors are strings, with the client's explanation.

use std::sync::Arc;

use rustmas_capture_driver::{Capture, Options, Stop, explain};
use rustmas_configurator_app_bridge::{
    CaptureMessage, HEADER_HEIGHT, HEADER_REQUEST, HEADER_WIDTH, Outcome, Reply, ResultOutcome,
    Settings,
};
use rustmas_webapi_client::capture::{CaptureClient, CaptureClientError};
use tauri::{Manager, State, ipc::Channel};
use tauri_plugin_rustmas_device::DeviceExt;
use webapi_model::capture::{
    CaptureLightsRequest, CaptureSessionList, CaptureSessionStatus, CaptureView,
    CaptureViewDetections, ReplacePointsResponse,
};

use crate::{
    rig::{AppRig, Device, Incoming, Pending},
    settings,
    state::{AppState, Running},
};

type Result<T> = std::result::Result<T, String>;

fn failed(what: &str, error: &CaptureClientError) -> String {
    format!("cannot {what}: {}", explain(error))
}

fn client(state: &AppState) -> Result<CaptureClient> {
    let server = state.settings().server;
    if server.is_empty() {
        return Err("there is no server address yet".to_owned());
    }
    let url = settings::parse_server(&server)?;
    CaptureClient::new(url).map_err(|e| failed("create the client", &e))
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
    client(&state)?
        .list_sessions()
        .await
        .map_err(|e| failed("list the sessions", &e))
}

#[tauri::command]
pub async fn session_status(
    state: State<'_, AppState>,
    id: String,
) -> Result<CaptureSessionStatus> {
    client(&state)?
        .session_status(&id)
        .await
        .map_err(|e| failed("read the session", &e))
}

#[tauri::command]
pub async fn session_delete(state: State<'_, AppState>, id: String) -> Result<()> {
    client(&state)?
        .delete_session(&id)
        .await
        .map_err(|e| failed("delete the session", &e))
}

#[tauri::command]
pub async fn session_release(state: State<'_, AppState>, id: String) -> Result<()> {
    client(&state)?
        .release_session(&id)
        .await
        .map_err(|e| failed("release the lights", &e))
}

/// The computed positions, or why there are none (422: for example a view is missing).
#[tauri::command]
pub async fn session_result(state: State<'_, AppState>, id: String) -> Result<ResultOutcome> {
    match client(&state)?.result(&id).await {
        Ok(result) => Ok(ResultOutcome::Positions(result.points)),
        Err(CaptureClientError::Api {
            status: 422,
            message,
        }) => Ok(ResultOutcome::NotAvailable(message)),
        Err(error) => Err(failed("compute the positions", &error)),
    }
}

/// Makes the result the active points. Applying twice does no harm, so a lost answer is retried.
#[tauri::command]
pub async fn session_apply(
    state: State<'_, AppState>,
    id: String,
) -> Result<ReplacePointsResponse> {
    let client = client(&state)?;
    let mut attempt = 1;
    loop {
        match client.apply_session(&id).await {
            Err(CaptureClientError::NoAnswer(_)) if attempt < 3 => {
                attempt += 1;
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
            result => return result.map_err(|e| failed("apply the positions", &e)),
        }
    }
}

#[tauri::command]
pub async fn view_detections(
    state: State<'_, AppState>,
    id: String,
    view: CaptureView,
) -> Result<CaptureViewDetections> {
    client(&state)?
        .detections(&id, view)
        .await
        .map_err(|e| failed("read the detections", &e))
}

/// The reference picture without marks, as uploaded: the bytes only. The web view takes
/// the format from them, and the EXIF orientation is applied by its `<img>`.
#[tauri::command]
pub async fn view_reference_raw(
    state: State<'_, AppState>,
    id: String,
    view: CaptureView,
) -> Result<tauri::ipc::Response> {
    let (_, bytes) = client(&state)?
        .reference_raw(&id, view)
        .await
        .map_err(|e| failed("read the reference picture", &e))?;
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
    client(&state)?
        .reject_lights(&id, view, &CaptureLightsRequest { lights, attempt })
        .await
        .map_err(|e| failed("reject the detections", &e))
}

#[tauri::command]
pub async fn view_restore(
    state: State<'_, AppState>,
    id: String,
    view: CaptureView,
    lights: Vec<usize>,
    attempt: Option<u32>,
) -> Result<CaptureViewDetections> {
    client(&state)?
        .restore_lights(&id, view, &CaptureLightsRequest { lights, attempt })
        .await
        .map_err(|e| failed("restore the detections", &e))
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
    let client = client(&state)?;
    let pending = Arc::new(Pending::default());
    let (cancel_sender, cancel) = rustmas_capture_driver::Cancel::manual();
    state.begin_capture(Running {
        cancel: cancel_sender,
        pending: pending.clone(),
    })?;
    let rig = AppRig::new(on_message, pending, PhoneDevice(app.clone()));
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
            format!("cannot start the capture: {e}")
        })?;
    Ok(())
}

/// The answer to a request of the running capture.
#[tauri::command]
pub fn capture_reply(state: State<'_, AppState>, request_id: u64, reply: Reply) -> bool {
    state.deliver(request_id, Incoming::Reply(reply))
}

/// A picture for a request of the running capture, as raw JPEG bytes. The headers say which
/// request it answers and how large it is.
#[tauri::command]
pub fn capture_picture(
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<bool> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("expected the bytes of a JPEG".to_owned());
    };
    let number = |name: &str| -> Result<u64> {
        request
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| format!("the header {name} is missing or not a number"))
    };
    let id = number(HEADER_REQUEST)?;
    let width = u32::try_from(number(HEADER_WIDTH)?).map_err(|e| e.to_string())?;
    let height = u32::try_from(number(HEADER_HEIGHT)?).map_err(|e| e.to_string())?;
    Ok(state.deliver(
        id,
        Incoming::Picture {
            bytes: bytes.clone(),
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
