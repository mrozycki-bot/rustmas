//! Types of the light capture API (`/capture/`). The protocol is described in
//! `webapi/CAPTURE_API.md`.
//!
//! Success bodies must not have a field called `error`, because [`crate::ApiResponse`] would take
//! them for errors.

use std::{collections::BTreeMap, fmt};

use serde::{Deserialize, Serialize};

/// Largest number of lights in a session. Longer frames don't fit the light protocol, whose length
/// field is a 16-bit number of bytes.
pub const MAX_CAPTURE_LIGHT_COUNT: usize = 21_845;

/// Largest accepted size of an uploaded picture, in bytes.
pub const MAX_CAPTURE_PICTURE_BYTES: usize = 15 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureKind {
    /// Four views, which are combined into 3D positions.
    #[serde(rename = "3d")]
    ThreeD,
    /// Only the front view, for a flat layout.
    #[serde(rename = "2d")]
    TwoD,
}

impl CaptureKind {
    /// The views a session of this kind consists of, in the order they are normally captured.
    pub fn views(self) -> &'static [CaptureView] {
        match self {
            CaptureKind::ThreeD => &[
                CaptureView::Front,
                CaptureView::Right,
                CaptureView::Back,
                CaptureView::Left,
            ],
            CaptureKind::TwoD => &[CaptureView::Front],
        }
    }
}

/// Where the positions of a session come from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureSource {
    /// Pictures.
    #[default]
    Captured,
    /// The points file of an earlier version. There are no views, only positions.
    Imported,
}

/// Whether the positions of a session are the active points, which are a copy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureUsage {
    #[default]
    Unused,
    /// The active points were copied from the session, which has the same positions still.
    InUse,
    /// The session would give other positions now, if it were applied again.
    InUseChanged,
}

impl CaptureUsage {
    pub fn is_in_use(self) -> bool {
        self != CaptureUsage::Unused
    }
}

/// Longest name of a session, in characters.
pub const MAX_CAPTURE_NAME_LENGTH: usize = 100;

/// Longest description of a session, in characters.
pub const MAX_CAPTURE_DESCRIPTION_LENGTH: usize = 2000;

/// A side the lights are measured from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureView {
    Front,
    Right,
    Back,
    Left,
}

impl CaptureView {
    /// The name used in paths and in JSON.
    pub fn name(self) -> &'static str {
        match self {
            CaptureView::Front => "front",
            CaptureView::Right => "right",
            CaptureView::Back => "back",
            CaptureView::Left => "left",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        CaptureKind::ThreeD
            .views()
            .iter()
            .copied()
            .find(|view| view.name() == name)
    }
}

impl fmt::Display for CaptureView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// One of the two pictures taken of every light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CapturePicture {
    /// All lights off.
    Off,
    /// Only the measured light on.
    On,
}

/// What a view expects next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CaptureStep {
    /// A picture of one light.
    Light {
        index: usize,
        picture: CapturePicture,
    },
    /// The reference picture, with all lights on.
    Reference,
    /// Nothing: the view is complete.
    Complete,
}

impl fmt::Display for CaptureStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CaptureStep::Light {
                index,
                picture: CapturePicture::Off,
            } => write!(f, "the off picture of light {index}"),
            CaptureStep::Light {
                index,
                picture: CapturePicture::On,
            } => write!(f, "the on picture of light {index}"),
            CaptureStep::Reference => f.write_str("the reference picture"),
            CaptureStep::Complete => f.write_str("nothing, as the view is complete"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateCaptureSessionRequest {
    pub kind: CaptureKind,
    pub light_count: usize,
    #[serde(default)]
    pub debug_images: bool,
    /// See [`CaptureDetailsRequest`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Changes the texts which are given: `Some(None)`, `null` in JSON, removes one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureDetailsRequest {
    /// Up to [`MAX_CAPTURE_NAME_LENGTH`] characters, without line breaks. Needs not be unique.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "given"
    )]
    pub name: Option<Option<String>>,
    /// Up to [`MAX_CAPTURE_DESCRIPTION_LENGTH`] characters.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "given"
    )]
    pub description: Option<Option<String>>,
}

/// Backends which don't tell whether there are pictures can't delete them.
fn yes() -> bool {
    true
}

/// Tells `null` from a field which is missing.
fn given<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

/// What is subtracted from the positions of a session when they are read or applied.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct CaptureOffset {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureSessionStatus {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub usage: CaptureUsage,
    #[serde(default)]
    pub offset: CaptureOffset,
    #[serde(default)]
    pub source: CaptureSource,
    pub kind: CaptureKind,
    pub light_count: usize,
    pub debug_images: bool,
    /// UTC, in RFC 3339 format.
    pub created_at: String,
    /// Whether this session holds the lights.
    pub active: bool,
    /// Whether the lights show what the expected step of the current view needs.
    pub lights_ready: bool,
    /// Why the lights are not ready, if setting them failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_error: Option<String>,
    /// Number of physical light controllers of the backend. With none, nothing lights up.
    pub physical_endpoints: usize,
    /// The view which was started last.
    pub current_view: Option<CaptureView>,
    /// All views of the session.
    pub views: Vec<CaptureViewStatus>,
    #[serde(default)]
    pub outdated: CaptureOutdated,
    /// Not for an imported session, or once its pictures have been deleted, unless a view has been
    /// captured again since.
    #[serde(default = "yes")]
    pub pictures: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recalculation: Option<CaptureRecalculation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureViewStatus {
    pub view: CaptureView,
    /// The latest attempt, if the view has been started.
    pub latest: Option<CaptureAttemptStatus>,
    /// The latest completed attempt, which results and reviewing use. It differs from `latest`
    /// while a view is being redone.
    pub completed: Option<CaptureAttemptStatus>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureAttemptStatus {
    pub attempt: u32,
    /// The expected step.
    pub step: CaptureStep,
    /// Lights found with a confidence above 0.3, rejected ones included. `null` if the stored
    /// measurements cannot be read, see `problem`.
    pub detected: Option<usize>,
    /// Lights which were skipped.
    pub skipped: usize,
    /// Lights whose detection has been rejected.
    pub rejected: usize,
    /// Lights whose rejection was cleared by a recalculation, as they have been found somewhere else,
    /// until they are rejected or restored.
    #[serde(default)]
    pub to_check: usize,
    /// Whether a newer algorithm could find other lights in the pictures. Only for a completed
    /// attempt.
    #[serde(default)]
    pub outdated: bool,
    /// Whether the pictures are still there. Without them there is nothing to judge a detection by.
    #[serde(default = "yes")]
    pub pictures: bool,
    /// Why the stored measurements cannot be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureSessionList {
    /// Oldest first.
    pub sessions: Vec<CaptureSessionSummary>,
    /// Number of physical light controllers configured on the backend, if reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physical_endpoints: Option<usize>,
    /// Available disk space for captures on the backend, in bytes, if reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available_space_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureSessionState {
    /// Holds the lights.
    Active,
    Inactive,
    /// The stored data cannot be read. The session can only be deleted.
    Damaged,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureSessionSummary {
    pub id: String,
    pub state: CaptureSessionState,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub usage: CaptureUsage,
    #[serde(default)]
    pub source: CaptureSource,
    /// `null` for a damaged session, like the other optional fields.
    pub kind: Option<CaptureKind>,
    pub light_count: Option<usize>,
    pub created_at: Option<String>,
    /// Views with a completed attempt.
    pub completed_views: Vec<CaptureView>,
    /// Whether every view of the session has a completed attempt, or it is imported.
    pub complete: bool,
    /// Total size of the files of the session, in bytes.
    pub size_bytes: u64,
    #[serde(default)]
    pub outdated: CaptureOutdated,
    /// Not for an imported session, or once its pictures have been deleted, unless a view has been
    /// captured again since.
    #[serde(default = "yes")]
    pub pictures: bool,
    /// Lights to check in all views, see [`CaptureAttemptStatus::to_check`].
    #[serde(default)]
    pub to_check: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recalculation: Option<CaptureRecalculation>,
    /// Why the session is damaged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// What was made by an older algorithm than the current one, so that calculating it again could give
/// something else.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureOutdated {
    /// The detections of at least one completed view.
    pub detections: bool,
    /// The stored positions. Not if there are none yet, or if they will be computed again anyway.
    pub positions: bool,
}

/// What to calculate again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureRecalculationSource {
    /// The positions, from the detections. Done when the request is answered.
    Detections,
    /// The detections, from the pictures, and then the positions. Takes minutes, in the background.
    Pictures,
}

/// How finding the lights again in the pictures of a session is getting on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CaptureRecalculation {
    /// Counts pairs of pictures.
    Running { done: usize, total: usize },
    /// Nothing has changed. Forgotten when the next one starts, or the backend.
    Failed { reason: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureRecalculateRequest {
    pub from: CaptureRecalculationSource,
}

/// The answer to starting and syncing a view, and to every upload, skip and retake.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureStepResponse {
    /// The attempt being captured. Name it in uploads, skips and retakes (`?attempt=`), so that
    /// they are never applied to another one.
    pub attempt: u32,
    /// The step expected now.
    pub step: CaptureStep,
    /// Whether the lights show what `step` needs. If not, `sync` before taking the next picture.
    pub lights_ready: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_error: Option<String>,
    /// What was found, after the on picture of a light.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detection: Option<CaptureDetection>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureDetection {
    pub index: usize,
    pub x: usize,
    pub y: usize,
    pub confidence: f64,
}

/// The detections of the latest completed attempt of a view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureViewDetections {
    /// The attempt these belong to. It changes when the view is redone.
    pub attempt: u32,
    /// Size of the pictures of the attempt, with their EXIF orientation applied.
    pub width: u32,
    pub height: u32,
    /// One entry for every light, in order.
    pub detections: Vec<CaptureLightDetection>,
    /// Where the user has marked the trunk of the tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trunk: Option<CapturePoint>,
}

/// A pixel of the pictures of a view, with their EXIF orientation applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturePoint {
    pub x: u32,
    pub y: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureLightDetection {
    pub index: usize,
    pub x: usize,
    pub y: usize,
    pub confidence: f64,
    /// Whether the confidence is above 0.3.
    pub detected: bool,
    pub skipped: bool,
    pub rejected: bool,
    /// See [`CaptureAttemptStatus::to_check`].
    #[serde(default)]
    pub to_check: bool,
}

/// Lights whose detections are to be rejected or restored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureLightsRequest {
    pub lights: Vec<usize>,
    /// The attempt whose detections the client has looked at. If given and the latest completed
    /// attempt of the view is another one, nothing changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u32>,
}

/// Where the trunk of the tree is in a view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureTrunkRequest {
    /// Any point on the trunk. `null` removes the mark, and has to be given.
    #[serde(deserialize_with = "Option::deserialize")]
    pub trunk: Option<CapturePoint>,
    /// As in [`CaptureLightsRequest`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureResult {
    /// The position of every light. A light without a position is at `(-1, -1, -1)`.
    pub points: Vec<(f64, f64, f64)>,
    /// Which axes have the trunk at 0, because it is marked in a view.
    #[serde(default)]
    pub trunk: CaptureTrunkAxes,
    #[serde(default)]
    pub versions: CaptureVersions,
}

/// The versions of the algorithms a result comes from. `null` if unknown, which means older than
/// every known version.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureVersions {
    pub positions: Option<u32>,
    /// Of every view.
    pub detections: BTreeMap<CaptureView, Option<u32>>,
}

/// The axes which are centered on the trunk. The others are centered on the outermost lights.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureTrunkAxes {
    /// Marked in the picture from the front or the back.
    pub x: bool,
    /// Marked in the picture from the right or the left.
    pub z: bool,
}

/// The answer to replacing the active points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplacePointsResponse {
    /// Number of active points now.
    pub point_count: usize,
    /// What happened to the running animation.
    pub animation: AnimationReload,
}

/// Optional machine-readable details included alongside `"error"` in capture API error responses.
/// Serialized flattened into the error JSON object with a `"code"` tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum CaptureErrorDetail {
    /// One or more views of the session do not have a completed attempt yet.
    MissingViews { views: Vec<CaptureView> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AnimationReload {
    /// No animation was running.
    NoAnimation,
    /// The animation was started again with the new points and the parameter values it had.
    Reloaded { animation_id: String },
    /// The animation could not be started with the new points, so it has been turned off.
    TurnedOff {
        animation_id: String,
        reason: String,
    },
}
