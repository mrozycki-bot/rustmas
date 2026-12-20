//! The camera through the web view: `getUserMedia`, locking what the platform lets us lock, and
//! grabbing frames. The types of `web-sys` miss the Image Capture extensions (`exposureMode`,
//! `whiteBalanceMode`, `focusMode`, `requestVideoFrameCallback`), so those go through `Reflect`.

use js_sys::{Array, Function, Promise, Reflect};
use rustmas_configurator_app_bridge::{JPEG_QUALITY, Lang, MAX_PICTURE_SIDE, driver::CameraInfo};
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

fn window(lang: Lang) -> Result<web_sys::Window, String> {
    web_sys::window().ok_or_else(|| {
        match lang {
            Lang::En => "there is no window",
            Lang::Pl => "brak okna przeglądarki",
        }
        .to_owned()
    })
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
    what_en: &str,
    what_pl: &str,
    lang: Lang,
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
            let seconds = milliseconds / 1000;
            match lang {
                Lang::En => format!("{what_en} took more than {seconds} seconds"),
                Lang::Pl => format!("{what_pl} trwało dłużej niż {seconds} s"),
            }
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
fn permission_hint(lang: Lang, error: &JsValue) -> Option<String> {
    let name = Reflect::get(error, &"name".into()).ok()?.as_string()?;
    match (lang, name.as_str()) {
        (Lang::En, "NotAllowedError" | "SecurityError") => Some(
            "The camera is not allowed. Allow the camera for this app in the settings of the \
             phone (Settings, Apps, Rustmas Configurator, Permissions), then try again"
                .to_owned(),
        ),
        (Lang::Pl, "NotAllowedError" | "SecurityError") => Some(
            "Brak uprawnień do aparatu. Zezwól tej aplikacji na dostęp do aparatu w ustawieniach \
             telefonu (Ustawienia, Aplikacje, Konfigurator Rustmas, Uprawnienia), a następnie \
             spróbuj ponownie"
                .to_owned(),
        ),
        (Lang::En, "NotFoundError" | "OverconstrainedError") => {
            Some("This device has no camera which can be used".to_owned())
        }
        (Lang::Pl, "NotFoundError" | "OverconstrainedError") => {
            Some("To urządzenie nie ma aparatu, którego można użyć".to_owned())
        }
        (Lang::En, "NotReadableError" | "AbortError") => Some(
            "The camera cannot be used: another app may be using it. Close that app and try \
             again"
                .to_owned(),
        ),
        (Lang::Pl, "NotReadableError" | "AbortError") => Some(
            "Nie można użyć aparatu: prawdopodobnie korzysta z niego inna aplikacja. Zamknij ją \
             i spróbuj ponownie"
                .to_owned(),
        ),
        _ => None,
    }
}

/// Sets one of the modes of the Image Capture extensions to manual, if the track offers it.
/// Returns whether it is locked now.
async fn lock(track: &MediaStreamTrack, capabilities: &JsValue, mode: &str, lang: Lang) -> bool {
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
        Ok(promise) => within(promise, SETTING_TIMEOUT_MS, "locking", "blokowanie", lang)
            .await
            .is_ok(),
        Err(_) => false,
    }
}

/// Opens the camera, shows it in `video`, and locks what can be locked.
pub async fn open(
    video: &HtmlVideoElement,
    previous: Option<&Camera>,
    lang: Lang,
) -> Result<(Camera, CameraInfo), String> {
    // The old one has to let go of the device first.
    if let Some(previous) = previous {
        previous.close();
    }
    let devices = window(lang)?.navigator().media_devices().map_err(|_| {
        match lang {
            Lang::En => "the web view has no camera access",
            Lang::Pl => "widok sieciowy nie ma dostępu do aparatu",
        }
        .to_owned()
    })?;
    let constraints = js_sys::JSON::parse(
        r#"{"video":{"facingMode":"environment","width":{"ideal":1920}},"audio":false}"#,
    )
    .map_err(text)?;
    let promise = devices
        .get_user_media_with_constraints(&constraints.unchecked_into())
        .map_err(text)?;
    let stream: MediaStream = JsFuture::from(promise)
        .await
        .map_err(|error| permission_hint(lang, &error).unwrap_or_else(|| text(error)))?
        .unchecked_into();
    let camera = Camera {
        stream: stream.clone(),
    };
    video.set_src_object(Some(&stream));
    video.set_muted(true);
    video.set_attribute("playsinline", "").map_err(text)?;
    if let Ok(played) = video.play() {
        // Whether it plays shows below, by the size of the picture.
        let _ = within(
            played,
            SETTING_TIMEOUT_MS,
            "starting the video",
            "uruchamianie wideo",
            lang,
        )
        .await;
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
        return Err(match lang {
            Lang::En => "the camera does not deliver pictures",
            Lang::Pl => "aparat nie dostarcza obrazu",
        }
        .to_owned());
    }

    let track: MediaStreamTrack = stream.get_video_tracks().get(0).dyn_into().map_err(|_| {
        match lang {
            Lang::En => "the camera has no video track",
            Lang::Pl => "aparat nie ma ścieżki wideo",
        }
        .to_owned()
    })?;
    let capabilities = Reflect::get(&track, &"getCapabilities".into())
        .ok()
        .and_then(|function| function.dyn_into::<Function>().ok())
        .and_then(|function| function.call0(&track).ok())
        .unwrap_or(JsValue::UNDEFINED);
    let mut locked = Vec::new();
    let mut open_modes = Vec::new();
    for (mode, name_en, name_pl) in [
        ("exposureMode", "exposure", "ekspozycja"),
        ("whiteBalanceMode", "white balance", "balans bieli"),
        ("focusMode", "focus", "ostrość"),
    ] {
        let name = match lang {
            Lang::En => name_en,
            Lang::Pl => name_pl,
        };
        if lock(&track, &capabilities, mode, lang).await {
            locked.push(name);
        } else {
            open_modes.push(name);
        }
    }
    let (upload_width, upload_height) = fit_within(width, height, MAX_PICTURE_SIDE);
    let description = words::webview_camera_description(
        lang,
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
async fn next_frame(video: &HtmlVideoElement, lang: Lang) -> Result<(), String> {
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
    within(
        promise,
        FRAME_TIMEOUT_MS,
        "the next frame",
        "oczekiwanie na kolejną klatkę",
        lang,
    )
    .await
    .map(drop)
}

/// A JPEG of the first frame presented after this call, scaled to at most
/// [`MAX_PICTURE_SIDE`] pixels on its long side. Returns it as base64, and its size.
pub async fn grab(video: &HtmlVideoElement, lang: Lang) -> Result<(String, u32, u32), String> {
    next_frame(video, lang).await?;
    let (source_width, source_height) = (video.video_width(), video.video_height());
    if source_width == 0 || source_height == 0 {
        return Err(match lang {
            Lang::En => "the camera does not deliver pictures",
            Lang::Pl => "aparat nie dostarcza obrazu",
        }
        .to_owned());
    }
    let (width, height) = fit_within(source_width, source_height, MAX_PICTURE_SIDE);
    let document = window(lang)?.document().ok_or(match lang {
        Lang::En => "there is no document",
        Lang::Pl => "brak dokumentu",
    })?;
    let canvas: HtmlCanvasElement = document
        .create_element("canvas")
        .map_err(text)?
        .unchecked_into();
    canvas.set_width(width);
    canvas.set_height(height);
    let context: CanvasRenderingContext2d = canvas
        .get_context("2d")
        .map_err(text)?
        .ok_or(match lang {
            Lang::En => "the canvas has no 2d context",
            Lang::Pl => "element canvas nie ma kontekstu 2D",
        })?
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
        .ok_or(match lang {
            Lang::En => "the picture could not be encoded as a JPEG",
            Lang::Pl => "nie udało się zakodować zdjęcia jako JPEG",
        })?;
    Ok((data.to_owned(), width, height))
}
