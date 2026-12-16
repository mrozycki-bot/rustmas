//! The camera through the web view: `getUserMedia`, locking what the platform lets us lock, and
//! grabbing frames. The types of `web-sys` miss the Image Capture extensions (`exposureMode`,
//! `whiteBalanceMode`, `focusMode`, `requestVideoFrameCallback`), so those go through `Reflect`.

use js_sys::{Array, Function, Promise, Reflect};
use rustmas_configurator_app_bridge::{JPEG_QUALITY, MAX_PICTURE_SIDE, driver::CameraInfo};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    CanvasRenderingContext2d, HtmlCanvasElement, HtmlVideoElement, MediaStream, MediaStreamTrack,
};

use crate::geometry::fit_within;

/// How long a frame may take to arrive before the camera is taken for stuck.
const FRAME_TIMEOUT_MS: i32 = 5_000;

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

fn window() -> Result<web_sys::Window, String> {
    web_sys::window().ok_or_else(|| "there is no window".to_owned())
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
async fn within(promise: Promise, milliseconds: i32, what: &str) -> Result<JsValue, String> {
    let timeout = Promise::new(&mut |_, reject| {
        if let Some(window) = web_sys::window() {
            let _ =
                window.set_timeout_with_callback_and_timeout_and_arguments_0(&reject, milliseconds);
        }
    });
    let race = Promise::race(&Array::of2(&promise, &timeout));
    JsFuture::from(race).await.map_err(|error| {
        if error.is_undefined() {
            format!("{what} took more than {} seconds", milliseconds / 1000)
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
fn permission_hint(error: &JsValue) -> Option<String> {
    let name = Reflect::get(error, &"name".into()).ok()?.as_string()?;
    match name.as_str() {
        "NotAllowedError" | "SecurityError" => Some(
            "The camera is not allowed. Allow the camera for this app in the settings of the \
             phone (Settings, Apps, Rustmas Configurator, Permissions), then try again"
                .to_owned(),
        ),
        "NotFoundError" | "OverconstrainedError" => {
            Some("This device has no camera which can be used".to_owned())
        }
        "NotReadableError" | "AbortError" => Some(
            "The camera cannot be used: another app may be using it. Close that app and try \
             again"
                .to_owned(),
        ),
        _ => None,
    }
}

/// Sets one of the modes of the Image Capture extensions to manual, if the track offers it.
/// Returns whether it is locked now.
async fn lock(track: &MediaStreamTrack, capabilities: &JsValue, mode: &str) -> bool {
    let offered = Reflect::get(capabilities, &mode.into())
        .ok()
        .map(|modes| {
            Array::from(&modes)
                .iter()
                .any(|value| value.as_string().as_deref() == Some("manual"))
        })
        .unwrap_or(false);
    if !offered {
        return false;
    }
    let entry = js_sys::Object::new();
    let _ = Reflect::set(&entry, &mode.into(), &"manual".into());
    let constraints = js_sys::Object::new();
    let _ = Reflect::set(&constraints, &"advanced".into(), &Array::of1(&entry));
    match track.apply_constraints_with_constraints(&constraints.unchecked_into()) {
        Ok(promise) => JsFuture::from(promise).await.is_ok(),
        Err(_) => false,
    }
}

/// Opens the camera, shows it in `video`, and locks what can be locked.
pub async fn open(
    video: &HtmlVideoElement,
    previous: Option<&Camera>,
) -> Result<(Camera, CameraInfo), String> {
    // The old one has to let go of the device first.
    if let Some(previous) = previous {
        previous.close();
    }
    let devices = window()?
        .navigator()
        .media_devices()
        .map_err(|_| "the web view has no camera access".to_owned())?;
    let constraints = js_sys::JSON::parse(
        r#"{"video":{"facingMode":"environment","width":{"ideal":1920}},"audio":false}"#,
    )
    .map_err(text)?;
    let promise = devices
        .get_user_media_with_constraints(&constraints.unchecked_into())
        .map_err(text)?;
    let stream: MediaStream = JsFuture::from(promise)
        .await
        .map_err(|error| permission_hint(&error).unwrap_or_else(|| text(error)))?
        .unchecked_into();
    let camera = Camera {
        stream: stream.clone(),
    };
    video.set_src_object(Some(&stream));
    video.set_muted(true);
    video.set_attribute("playsinline", "").map_err(text)?;
    if let Ok(played) = video.play() {
        let _ = JsFuture::from(played).await;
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
        return Err("the camera does not deliver pictures".to_owned());
    }

    let track: MediaStreamTrack = stream
        .get_video_tracks()
        .get(0)
        .dyn_into()
        .map_err(|_| "the camera has no video track".to_owned())?;
    let capabilities = Reflect::get(&track, &"getCapabilities".into())
        .ok()
        .and_then(|function| function.dyn_into::<Function>().ok())
        .and_then(|function| function.call0(&track).ok())
        .unwrap_or(JsValue::UNDEFINED);
    let mut locked = Vec::new();
    let mut open_modes = Vec::new();
    for (mode, name) in [
        ("exposureMode", "exposure"),
        ("whiteBalanceMode", "white balance"),
        ("focusMode", "focus"),
    ] {
        if lock(&track, &capabilities, mode).await {
            locked.push(name);
        } else {
            open_modes.push(name);
        }
    }
    let (upload_width, upload_height) = fit_within(width, height, MAX_PICTURE_SIDE);
    let mut description = if (width, height) == (upload_width, upload_height) {
        format!("The camera delivers {width}x{height} pictures")
    } else {
        format!(
            "The camera delivers {width}x{height} pictures, which are uploaded as \
             {upload_width}x{upload_height}"
        )
    };
    description.push_str(&if locked.is_empty() {
        ". Nothing could be locked: exposure, white balance and focus are automatic".to_owned()
    } else if open_modes.is_empty() {
        format!(". Locked: {}", locked.join(", "))
    } else {
        format!(
            ". Locked: {}. Automatic: {}",
            locked.join(", "),
            open_modes.join(", ")
        )
    });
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
async fn next_frame(video: &HtmlVideoElement) -> Result<(), String> {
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
    within(promise, FRAME_TIMEOUT_MS, "the next frame")
        .await
        .map(drop)
}

/// A JPEG of the first frame presented after this call, scaled to at most
/// [`MAX_PICTURE_SIDE`] pixels on its long side. Returns the bytes and the size.
pub async fn grab(video: &HtmlVideoElement) -> Result<(Vec<u8>, u32, u32), String> {
    next_frame(video).await?;
    let (source_width, source_height) = (video.video_width(), video.video_height());
    if source_width == 0 || source_height == 0 {
        return Err("the camera does not deliver pictures".to_owned());
    }
    let (width, height) = fit_within(source_width, source_height, MAX_PICTURE_SIDE);
    let document = window()?.document().ok_or("there is no document")?;
    let canvas: HtmlCanvasElement = document
        .create_element("canvas")
        .map_err(text)?
        .unchecked_into();
    canvas.set_width(width);
    canvas.set_height(height);
    let context: CanvasRenderingContext2d = canvas
        .get_context("2d")
        .map_err(text)?
        .ok_or("the canvas has no 2d context")?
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
    let promise = Promise::new(&mut |resolve, reject| {
        let rejecting = reject.clone();
        let callback = Closure::once_into_js(move |blob: JsValue| {
            if blob.is_null() {
                let _ = rejecting.call1(
                    &JsValue::UNDEFINED,
                    &"the picture could not be encoded".into(),
                );
            } else {
                let _ = resolve.call1(&JsValue::UNDEFINED, &blob);
            }
        });
        if let Err(error) = canvas.to_blob_with_type_and_encoder_options(
            callback.unchecked_ref(),
            "image/jpeg",
            &JPEG_QUALITY.into(),
        ) {
            let _ = reject.call1(&JsValue::UNDEFINED, &error);
        }
    });
    let blob: web_sys::Blob = within(promise, FRAME_TIMEOUT_MS, "encoding the picture")
        .await?
        .unchecked_into();
    let buffer = JsFuture::from(blob.array_buffer()).await.map_err(text)?;
    Ok((js_sys::Uint8Array::new(&buffer).to_vec(), width, height))
}
