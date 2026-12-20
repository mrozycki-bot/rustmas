//! What the native core and the web view of the configurator app say to each other, beyond the
//! types of the capture API (`webapi-model`) and of the driver (`rustmas-capture-driver`).
//!
//! A capture is a conversation. The UI starts it with the driver's `Options` and a channel. Over
//! the channel the core sends [`CaptureMessage`]s: what the driver reports, requests for the
//! camera and the person (every with an ID), and the end. The UI answers a request with
//! `capture_reply` ([`Reply`]), except a picture, which goes to `capture_picture` as a base64
//! string (Tauri cannot pass raw bytes to a command on Android) with the ID of the request and
//! its size.

use rustmas_capture_driver::{Aim, Answer, CameraInfo, Event, Question};
use serde::{Deserialize, Serialize};
use webapi_model::capture::CaptureView;

pub use rustmas_capture_driver as driver;

/// The longest side of a picture which is uploaded.
pub const MAX_PICTURE_SIDE: u32 = 1920;
/// The quality of the JPEG the web view makes of a frame.
pub const JPEG_QUALITY: f64 = 0.92;

/// The language of the app, chosen from the operating system's preferred languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    En,
    Pl,
}

impl Lang {
    /// Picks the supported language that appears earliest in the OS preferred language list.
    /// Accepts BCP 47 and POSIX tags (e.g. `"pl-PL"`, `"pl"`, `"en_US.UTF-8"`). Falls back to
    /// English when none match.
    pub fn from_languages<S: AsRef<str>>(tags: impl IntoIterator<Item = S>) -> Self {
        for tag in tags {
            if let Some(lang) = Self::from_tag(tag.as_ref()) {
                return lang;
            }
        }
        Self::En
    }

    /// Parses a single BCP 47 or POSIX language tag into a supported language, if any.
    pub fn from_tag(tag: &str) -> Option<Self> {
        let primary = tag.trim().split(['-', '_', '.', '@']).next().unwrap_or("");
        if primary.eq_ignore_ascii_case("pl") {
            Some(Self::Pl)
        } else if primary.eq_ignore_ascii_case("en") {
            Some(Self::En)
        } else {
            None
        }
    }

    /// BCP 47 language code for `<html lang="...">`.
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Pl => "pl",
        }
    }
}

/// Which camera takes the pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CameraSource {
    /// `getUserMedia` in the web view: works everywhere, locks what the web view allows.
    #[default]
    WebView,
    /// The plugin's own camera (Camera2, AVFoundation): a preview behind the web view, exposure,
    /// white balance and focus locked, frames with timestamps.
    Native,
}

/// Kept by the core, in a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// The address of the backend, as the user typed it.
    pub server: String,
    /// How long the lights and the camera get to catch up after the lights have been set.
    pub settle_ms: u64,
    /// Missing in files of earlier versions.
    #[serde(default)]
    pub camera: CameraSource,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            server: String::new(),
            settle_ms: 300,
            camera: CameraSource::default(),
        }
    }
}

/// What the core asks of the web view during a capture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Request {
    /// Opens (or reopens) the camera. Answered with [`Reply::Camera`].
    OpenCamera,
    /// Takes the first picture which is presented after this request. Answered with a picture
    /// (`capture_picture`) or [`Reply::Failed`].
    TakePicture,
    /// Has the user aim the camera. Answered with [`Reply::Aimed`].
    Aim(Aim),
    /// Puts something to the user. Answered with [`Reply::Answer`].
    Ask(Question),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Reply {
    Camera(Result<CameraInfo, String>),
    Aimed(Result<(), String>),
    Answer(Answer),
    /// The request could not be carried out.
    Failed(String),
}

/// How a capture has ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Outcome {
    /// Every view is captured and the lights are released.
    Complete { session: String },
    /// The user stopped it.
    Stopped { session: Option<String> },
    Failed {
        reason: String,
        session: Option<String>,
    },
}

/// Sent over the channel of a capture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CaptureMessage {
    Event(Event),
    Request { id: u64, request: Request },
    Finished(Outcome),
}

/// What `session_result` tells.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ResultOutcome {
    /// The positions, `(-1, -1, -1)` for a light without one.
    Positions(Vec<(f64, f64, f64)>),
    /// One or more views of the session have no completed attempt yet.
    MissingViews(Vec<CaptureView>),
    /// The backend cannot compute them for another reason, and says why.
    NotAvailable(String),
}

#[cfg(test)]
mod tests {
    use super::Lang;

    #[test]
    fn picks_first_supported_language() {
        assert_eq!(Lang::from_languages(["pl-PL", "en-US"]), Lang::Pl);
        assert_eq!(Lang::from_languages(["pl"]), Lang::Pl);
        assert_eq!(Lang::from_languages(["PL_pl.UTF-8"]), Lang::Pl);
        assert_eq!(Lang::from_languages(["de-DE", "pl-PL", "en-US"]), Lang::Pl);
        assert_eq!(Lang::from_languages(["en-US", "pl-PL"]), Lang::En);
        assert_eq!(Lang::from_languages(["de-DE", "fr-FR"]), Lang::En);
        assert_eq!(Lang::from_languages(Vec::<&str>::new()), Lang::En);
        assert_eq!(Lang::from_languages(["C", "POSIX"]), Lang::En);
    }
}
