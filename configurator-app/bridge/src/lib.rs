//! What the native core and the web view of the configurator app say to each other, beyond the
//! types of the capture API (`webapi-model`) and of the driver (`rustmas-capture-driver`).
//!
//! A capture is a conversation. The UI starts it with the driver's `Options` and a channel. Over
//! the channel the core sends [`CaptureMessage`]s: what the driver reports, requests for the
//! camera and the person (every with an ID), and the end. The UI answers a request with
//! `capture_reply` ([`Reply`]), except a picture, which goes as raw bytes to `capture_picture`
//! with the [`HEADER_REQUEST`], [`HEADER_WIDTH`] and [`HEADER_HEIGHT`] headers.

use rustmas_capture_driver::{Aim, Answer, CameraInfo, Event, Question};
use serde::{Deserialize, Serialize};

pub use rustmas_capture_driver as driver;

/// Headers of `capture_picture`.
pub const HEADER_REQUEST: &str = "request-id";
pub const HEADER_WIDTH: &str = "width";
pub const HEADER_HEIGHT: &str = "height";

/// The longest side of a picture which is uploaded.
pub const MAX_PICTURE_SIDE: u32 = 1920;
/// The quality of the JPEG the web view makes of a frame.
pub const JPEG_QUALITY: f64 = 0.92;

/// Kept by the core, in a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// The address of the backend, as the user typed it.
    pub server: String,
    /// How long the lights and the camera get to catch up after the lights have been set.
    pub settle_ms: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            server: String::new(),
            settle_ms: 300,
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
    /// The backend cannot compute them (for example a view is missing), and says why.
    NotAvailable(String),
}
