//! What crosses between the driver and a user interface: events, problems, questions and options.
//! Everything here is data, not sentences: a frontend words it in its own way, and may send it
//! over a wire (hence `serde`).

use std::time::Duration;

use serde::{Deserialize, Serialize};
use webapi_model::capture::{CaptureDetection, CaptureKind, CaptureStep, CaptureView};

/// How an [`Event`] is to be taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Level {
    Info,
    Warning,
}

/// Why an on picture cannot be compared with the off picture of its light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Spoiled {
    /// It hasn't been taken here, so nothing is known about it.
    Unknown,
    CameraReopened,
    UserAsked,
    TooOld,
}

/// What an opened camera delivers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraInfo {
    pub description: String,
    /// Width and height of its frames.
    pub size: (i32, i32),
}

/// What the driver tells the user. Errors are the client's explanation as a string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Event {
    /// The session is known (created or resumed), and may hold the lights.
    SessionKnown {
        session: String,
    },
    /// A session which was thought to be ours is not.
    SessionForgotten,
    /// A session found although the answer to its creation got lost.
    SessionRecovered {
        session: String,
    },
    SessionAlreadyActive,
    DebugImagesUnavailable,
    /// Capturing begins.
    Capturing {
        session: String,
        light_count: usize,
    },
    /// The backend has no physical endpoints: no real light will light up.
    NoPhysicalEndpoints,
    /// A completed view which is not captured again.
    ViewAlreadyComplete {
        view: CaptureView,
        detected: Option<usize>,
        light_count: usize,
    },
    /// A view whose redoing was not finished, and is captured again.
    UnfinishedViewRedone {
        view: CaptureView,
    },
    /// An attempt at a view starts being captured.
    ViewStarted {
        view: CaptureView,
        attempt: u32,
    },
    Camera {
        description: String,
    },
    CameraReopening,
    /// The camera cannot be opened.
    CameraTrouble {
        reason: String,
    },
    PictureFailed {
        reason: String,
    },
    /// How far the current view is.
    Progress {
        view: CaptureView,
        done: usize,
        total: usize,
        found: usize,
    },
    /// The progress is not shown anymore.
    ProgressEnd,
    /// What was found in the on picture of a light.
    Detection(CaptureDetection),
    LightSkipped {
        view: CaptureView,
        index: usize,
    },
    LightGivingUp {
        index: usize,
        attempts: u32,
        error: String,
    },
    /// Both pictures of a light are taken again.
    Retaking {
        index: usize,
        reason: Spoiled,
    },
    LightsNotSet {
        step: CaptureStep,
        reason: String,
    },
    CannotSetLights {
        step: CaptureStep,
        error: String,
    },
    TakingLightsAgain,
    LookingAgain {
        error: String,
    },
    StepRefused {
        step: CaptureStep,
        view: CaptureView,
        error: String,
    },
    StartRefused {
        view: CaptureView,
        error: String,
    },
    TryingAgain {
        error: String,
    },
    BackendFailed {
        error: String,
    },
    ListingFailed {
        error: String,
    },
    CreateFailed {
        error: String,
    },
    OutageBegun {
        error: String,
    },
    OutageContinues {
        seconds: u64,
        error: String,
    },
    OutageOver,
    /// A completed view. `detected` is not known for every backend.
    ViewComplete {
        view: CaptureView,
        detected: Option<usize>,
        light_count: usize,
        skipped: usize,
    },
    /// The lights which were skipped, or why that is not known.
    SkippedLights {
        view: CaptureView,
        lights: Result<Vec<usize>, String>,
    },
    FewLightsFound {
        view: CaptureView,
    },
    LightsReleased,
    CouldNotRelease {
        error: String,
    },
}

impl Event {
    pub fn level(&self) -> Level {
        use Event::*;
        match self {
            SessionAlreadyActive
            | DebugImagesUnavailable
            | NoPhysicalEndpoints
            | CameraTrouble { .. }
            | PictureFailed { .. }
            | LightSkipped { .. }
            | LightGivingUp { .. }
            | LightsNotSet { .. }
            | CannotSetLights { .. }
            | StepRefused { .. }
            | StartRefused { .. }
            | TryingAgain { .. }
            | BackendFailed { .. }
            | ListingFailed { .. }
            | CreateFailed { .. }
            | OutageBegun { .. }
            | OutageContinues { .. }
            | SkippedLights { .. }
            | FewLightsFound { .. }
            | CouldNotRelease { .. } => Level::Warning,
            _ => Level::Info,
        }
    }
}

/// Something which takes the user to fix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Problem {
    CameraCannotOpen {
        reason: String,
    },
    /// The attempt isn't being captured anymore.
    ViewLost {
        view: CaptureView,
        reason: String,
    },
    /// The camera delivers other pictures than before.
    CameraChanged {
        view: CaptureView,
        reason: String,
    },
    /// Another session holds the lights.
    LightsBusy {
        error: String,
    },
    LightsCannotTurnOn {
        error: String,
    },
    LightsCannotTurnOnConflicts {
        error: String,
    },
    BackendKeepsFailing {
        error: String,
    },
    LightsCannotBeSet {
        error: String,
    },
    ViewCannotStart {
        view: CaptureView,
        error: String,
    },
    ViewKeepsBeingReplaced,
    LightsCannotBeSetFor {
        step: CaptureStep,
        view: CaptureView,
        error: String,
    },
    RequestsKeepFailing {
        step: CaptureStep,
        view: CaptureView,
        error: String,
    },
    BackendKeepsRefusing {
        step: CaptureStep,
        view: CaptureView,
        error: String,
    },
    PictureTooLarge {
        step: CaptureStep,
        view: CaptureView,
        error: String,
    },
    UploadKeepsFailing {
        error: String,
    },
    PicturesRetakenOften {
        view: CaptureView,
        index: usize,
        reason: Spoiled,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Question {
    /// Has the user fix something. Stopping is not an answer: it is done through `Cancel`.
    Confirm(Problem),
    /// The same, and the light may be skipped.
    RetryOrSkip { problem: Problem, index: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    Continue,
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AimReason {
    /// The first time for this attempt: the camera is positioned for the view.
    Position,
    /// The camera has been opened again, and may be another one.
    CameraReopened,
}

/// The user is to aim the camera for a view, and confirm when ready. All lights are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aim {
    pub view: CaptureView,
    pub kind: CaptureKind,
    pub reason: AimReason,
}

/// What to capture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Options {
    pub kind: CaptureKind,
    /// Of a new session. Ignored when resuming: the session has its name already, or none.
    #[serde(default)]
    pub name: Option<String>,
    /// `None` for [`DEFAULT_LIGHT_COUNT`], or the count of the resumed session.
    pub light_count: Option<usize>,
    /// The session to resume.
    pub session: Option<String>,
    /// Completed views to capture again.
    pub redo: Vec<CaptureView>,
    /// How long the lights and the camera get to catch up after the lights have been set.
    pub settle: Duration,
    pub debug_images: bool,
}

pub const DEFAULT_LIGHT_COUNT: usize = 500;
