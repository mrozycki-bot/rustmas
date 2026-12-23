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
use webapi_model::capture::{CaptureTrunkAxes, CaptureView};

pub mod i18n;

pub use i18n::{FluentValue, Locale, Translator};
pub use rustmas_capture_driver as driver;

/// The longest side of a picture which is uploaded.
pub const MAX_PICTURE_SIDE: u32 = 1920;
/// The quality of the JPEG the web view makes of a frame.
pub const JPEG_QUALITY: f64 = 0.92;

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
    CameraSize { width: u32, height: u32 },
    Request { id: u64, request: Request },
    Finished(Outcome),
}

/// What `session_result` tells.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ResultOutcome {
    /// The positions, `(-1, -1, -1)` for a light without one.
    Positions {
        points: Vec<(f64, f64, f64)>,
        /// Which axes are centered on the trunk.
        trunk: CaptureTrunkAxes,
    },
    /// One or more views of the session have no completed attempt yet.
    MissingViews(Vec<CaptureView>),
    /// The backend cannot compute them for another reason, and says why.
    NotAvailable(String),
}
