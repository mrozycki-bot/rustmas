//! The camera through the web view: `getUserMedia`, locking what the platform lets us lock, and
//! grabbing frames. The types of `web-sys` miss the Image Capture extensions (`exposureMode`,
//! `whiteBalanceMode`, `focusMode`, `requestVideoFrameCallback`), so those go through `Reflect`.

use js_sys::{Array, Function, Promise, Reflect};
use rustmas_configurator_app_bridge::{
    JPEG_QUALITY, MAX_PICTURE_SIDE, Translator, driver::CameraInfo,
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    CanvasRenderingContext2d, HtmlCanvasElement, HtmlVideoElement, MediaStream, MediaStreamTrack,
};

use crate::{geometry::fit_within, words};

/// How long a frame may take to arrive before the camera is taken for stuck.
const FRAME_TIMEOUT_MS: i32 = 5_000;
/// How long the web view has for starting the video or changing a setting of the camera, so that
/// a promise which is never settled cannot stall the capture.
const SETTING_TIMEOUT_MS: i32 = 2_000;

fn text(error: JsValue) -> String {
    error
        .as_string()
        .or_else(|| {
            Reflect::get(&error, &"message".into())
                .ok()
                .and_then(|message| message.as_string())
        })
        .unwrap_or_else(|| format!("{error:?}"))
}

fn window(t: &Translator) -> Result<web_sys::Window, String> {
    web_sys::window().ok_or_else(|| t.t("camera-err-no-window"))
}

/// Resolves after `milliseconds`.
pub async fn sleep(milliseconds: i32) {
    let promise = Promise::new(&mut |resolve, _| {
        if let Some(window) = web_sys::window() {
            let _ = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds);
        }
    });
    let _ = JsFuture::from(promise).await;
}

/// Waits for `promise`, but not longer than `milliseconds`.
async fn within(
    promise: Promise,
    milliseconds: i32,
    timeout_key: &str,
    t: &Translator,
) -> Result<JsValue, String> {
    let timeout = Promise::new(&mut |_, reject| {
        if let Some(window) = web_sys::window() {
            let _ =
                window.set_timeout_with_callback_and_timeout_and_arguments_0(&reject, milliseconds);
        }
    });
    let race = Promise::race(&Array::of2(&promise, &timeout));
    JsFuture::from(race).await.map_err(|error| {
        if error.is_undefined() {
            t.t_args(timeout_key, &[("seconds", (milliseconds / 1000).into())])
        } else {
            text(error)
        }
    })
}

/// An open camera.
pub struct Camera {
    stream: MediaStream,
}

impl Camera {
    /// Lets go of the camera.
    pub fn close(&self) {
        let tracks = self.stream.get_tracks();
        for track in tracks.iter() {
            if let Ok(track) = track.dyn_into::<MediaStreamTrack>() {
                track.stop();
            }
        }
    }
}

/// What the user is told when the system refuses the camera.
fn permission_hint(t: &Translator, error: &JsValue) -> Option<String> {
    let name = Reflect::get(error, &"name".into()).ok()?.as_string()?;
    let key = match name.as_str() {
        "NotAllowedError" | "SecurityError" => "camera-err-permission-android",
        "NotFoundError" | "OverconstrainedError" => "camera-err-not-found",
        "NotReadableError" | "AbortError" => "camera-err-in-use",
        _ => return None,
    };
    Some(t.t(key))
}

/// Sets one of the modes of the Image Capture extensions to manual, if the track offers it.
/// Returns whether it is locked now.
async fn lock(
    track: &MediaStreamTrack,
    capabilities: &JsValue,
    mode: &str,
    t: &Translator,
) -> bool {
    // A mode the web view doesn't know is `undefined` (WebKit has no `exposureMode`), which must
    // not reach `Array.from`: that throws, and ends the whole task without a word.
    let offered = Reflect::get(capabilities, &mode.into())
        .ok()
        .and_then(|modes| modes.dyn_into::<Array>().ok())
        .is_some_and(|modes| {
            modes
                .iter()
                .any(|value| value.as_string().as_deref() == Some("manual"))
        });
    if !offered {
        return false;
    }
    let entry = js_sys::Object::new();
    let _ = Reflect::set(&entry, &mode.into(), &"manual".into());
    let constraints = js_sys::Object::new();
    let _ = Reflect::set(&constraints, &"advanced".into(), &Array::of1(&entry));
    match track.apply_constraints_with_constraints(&constraints.unchecked_into()) {
        Ok(promise) => within(promise, SETTING_TIMEOUT_MS, "camera-err-timeout-locking", t)
            .await
            .is_ok(),
        Err(_) => false,
    }
}

/// Opens the camera, shows it in `video`, and locks what can be locked.
pub async fn open(
    video: &HtmlVideoElement,
    previous: Option<&Camera>,
    t: &Translator,
) -> Result<(Camera, CameraInfo), String> {
    // The old one has to let go of the device first.
    if let Some(previous) = previous {
        previous.close();
    }
    let devices = window(t)?
        .navigator()
        .media_devices()
        .map_err(|_| t.t("camera-err-no-media-devices"))?;
    let constraints = js_sys::JSON::parse(
        r#"{"video":{"facingMode":"environment","width":{"ideal":1920}},"audio":false}"#,
    )
    .map_err(text)?;
    let promise = devices
        .get_user_media_with_constraints(&constraints.unchecked_into())
        .map_err(text)?;
    let stream: MediaStream = JsFuture::from(promise)
        .await
        .map_err(|error| permission_hint(t, &error).unwrap_or_else(|| text(error)))?
        .unchecked_into();
    let camera = Camera {
        stream: stream.clone(),
    };
    video.set_src_object(Some(&stream));
    video.set_muted(true);
    video.set_attribute("playsinline", "").map_err(text)?;
    if let Ok(played) = video.play() {
        // Whether it plays shows below, by the size of the picture.
        let _ = within(played, SETTING_TIMEOUT_MS, "camera-err-timeout-video", t).await;
    }
    // Until it delivers pictures.
    for _ in 0..50 {
        if video.video_width() > 0 && video.ready_state() >= 2 {
            break;
        }
        sleep(100).await;
    }
    let (width, height) = (video.video_width(), video.video_height());
    if width == 0 || height == 0 {
        camera.close();
        return Err(t.t("camera-err-no-pictures"));
    }

    let track: MediaStreamTrack = stream
        .get_video_tracks()
        .get(0)
        .dyn_into()
        .map_err(|_| t.t("camera-err-no-video-track"))?;
    let capabilities = Reflect::get(&track, &"getCapabilities".into())
        .ok()
        .and_then(|function| function.dyn_into::<Function>().ok())
        .and_then(|function| function.call0(&track).ok())
        .unwrap_or(JsValue::UNDEFINED);
    let mut locked = Vec::new();
    let mut open_modes = Vec::new();
    for (mode, key) in [
        ("exposureMode", "camera-lock-exposure"),
        ("whiteBalanceMode", "camera-lock-white-balance"),
        ("focusMode", "camera-lock-focus"),
    ] {
        let name = t.t(key);
        if lock(&track, &capabilities, mode, t).await {
            locked.push(name);
        } else {
            open_modes.push(name);
        }
    }
    let (upload_width, upload_height) = fit_within(width, height, MAX_PICTURE_SIDE);
    let description = words::webview_camera_description(
        t,
        width,
        height,
        upload_width,
        upload_height,
        &locked,
        &open_modes,
    );
    Ok((
        camera,
        CameraInfo {
            description,
            size: (
                i32::try_from(upload_width).unwrap_or(i32::MAX),
                i32::try_from(upload_height).unwrap_or(i32::MAX),
            ),
        },
    ))
}

/// Resolves when the video has presented a frame after this call.
async fn next_frame(video: &HtmlVideoElement, t: &Translator) -> Result<(), String> {
    let function = Reflect::get(video, &"requestVideoFrameCallback".into())
        .ok()
        .and_then(|function| function.dyn_into::<Function>().ok());
    let promise = Promise::new(&mut |resolve, _| match &function {
        Some(function) => {
            let callback = Closure::once_into_js(move |_now: JsValue, _meta: JsValue| {
                let _ = resolve.call0(&JsValue::UNDEFINED);
            });
            let _ = function.call1(video, &callback);
        }
        None => {
            // Two animation frames: what is on the screen then has been decoded after the call.
            let window = web_sys::window().expect("there is a window");
            let again = window.clone();
            let first = Closure::once_into_js(move || {
                let second = Closure::once_into_js(move || {
                    let _ = resolve.call0(&JsValue::UNDEFINED);
                });
                let _ = again.request_animation_frame(second.unchecked_ref());
            });
            let _ = window.request_animation_frame(first.unchecked_ref());
        }
    });
    within(promise, FRAME_TIMEOUT_MS, "camera-err-timeout-frame", t)
        .await
        .map(drop)
}

/// A JPEG of the first frame presented after this call, scaled to at most
/// [`MAX_PICTURE_SIDE`] pixels on its long side. Returns it as base64, and its size.
pub async fn grab(video: &HtmlVideoElement, t: &Translator) -> Result<(String, u32, u32), String> {
    next_frame(video, t).await?;
    let (source_width, source_height) = (video.video_width(), video.video_height());
    if source_width == 0 || source_height == 0 {
        return Err(t.t("camera-err-no-pictures"));
    }
    let (width, height) = fit_within(source_width, source_height, MAX_PICTURE_SIDE);
    let document = window(t)?
        .document()
        .ok_or_else(|| t.t("camera-err-no-document"))?;
    let canvas: HtmlCanvasElement = document
        .create_element("canvas")
        .map_err(text)?
        .unchecked_into();
    canvas.set_width(width);
    canvas.set_height(height);
    let context: CanvasRenderingContext2d = canvas
        .get_context("2d")
        .map_err(text)?
        .ok_or_else(|| t.t("camera-err-no-canvas-2d"))?
        .unchecked_into();
    context
        .draw_image_with_html_video_element_and_dw_and_dh(
            video,
            0.0,
            0.0,
            f64::from(width),
            f64::from(height),
        )
        .map_err(text)?;
    // Synchronous, and base64 already, which is how the picture travels.
    let url = canvas
        .to_data_url_with_type_and_encoder_options("image/jpeg", &JPEG_QUALITY.into())
        .map_err(text)?;
    let data = url
        .strip_prefix("data:image/jpeg;base64,")
        .ok_or_else(|| t.t("camera-err-jpeg-encode"))?;
    Ok((data.to_owned(), width, height))
}
