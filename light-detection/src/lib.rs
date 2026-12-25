//! Light detection for Rustmas: finds a light in a pair of pictures (off and on), and turns
//! pixel detections, taken from one or four sides, into 3D positions (and 2D positions for a
//! flat layout).
//!
//! Pure functions only: no HTTP, no hardware, no file layout. Both parts are ports of the
//! configurator's code (`cv.rs` and `capture.rs`), with the bug fixes listed in
//! `docs/light-capture-plan.md`.
//!
//! A typical pair goes through [`decode_picture`], [`to_grayscale`] and [`detect_light`].

use std::fmt;

use nalgebra::Vector3;
use serde::{Deserialize, Serialize};

mod cameras;
mod compute;
mod csv_io;
mod detect;
mod picture;
mod tree;

pub use compute::compute_2d;
pub use csv_io::{
    CsvError, read_coordinates, read_view, write_coordinates, write_positions, write_view,
};
pub use detect::{
    DEBUG_STAGE_NAMES, DebugStage, StagePicture, detect_light, detect_light_with_stages,
    mark_light, to_grayscale,
};
/// The picture types of the `image` crate used in this crate's signatures.
pub use image::{GrayImage, Luma, Rgb, RgbImage};
pub use picture::{
    MAX_PICTURE_SIDE, PictureError, PictureFormat, decode_picture, detect_format, encode_gray_jpeg,
    encode_jpeg, inspect_picture,
};
pub use tree::{Tree, compute_3d, compute_3d_and_order, compute_3d_around_trunk};

/// Version of how lights are found in pictures: `detect.rs`, and the decoding in `picture.rs`. Raise
/// it whenever the detections change, so that captures made before can be recalculated.
/// `tests/versions.rs` notices most changes.
pub const DETECTION_VERSION: u32 = 1;

/// Version of how positions are computed from detections: `compute.rs`, `tree.rs` and `cameras.rs`.
/// Raise it whenever the positions change, like [`DETECTION_VERSION`].
pub const POSITIONS_VERSION: u32 = 1;

/// A value together with how sure we are about it. A value is trusted when its confidence is
/// above 0.3, see [`WithConfidence::confident`].
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct WithConfidence<T: Default> {
    pub inner: T,
    pub confidence: f64,
}

impl<T: Default> WithConfidence<T> {
    pub fn confident(&self) -> bool {
        self.confidence > 0.3
    }

    pub fn with_confidence(mut self, new_confidence: f64) -> Self {
        self.confidence = new_confidence;
        self
    }
}

/// A light found in a picture, in pixels.
pub type Detection = WithConfidence<(usize, usize)>;

/// The largest pixel coordinate accepted in a view, for either axis. Larger values are rejected
/// by [`read_view`] and by [`compute_2d`] and [`compute_3d`] (as [`ComputeError::PixelOutOfRange`]).
pub const MAX_PIXEL_COORDINATE: usize = 65_535;

/// Placeholder for a light that was not measured (for example, it failed to turn on). It keeps
/// the light's index in the list, so later lights do not shift.
pub const NOT_DETECTED: Detection = WithConfidence {
    inner: (0, 0),
    confidence: 0.0,
};

/// A computed light position in the tree's coordinate system.
pub type Position = WithConfidence<Vector3<f64>>;

/// One of the four sides the lights are measured from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Front,
    Right,
    Back,
    Left,
}

impl fmt::Display for View {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            View::Front => "front",
            View::Right => "right",
            View::Back => "back",
            View::Left => "left",
        };
        f.write_str(name)
    }
}

/// Errors from computing positions.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ComputeError {
    /// `normalize` needs at least two confident detections in a view.
    #[error("not enough confident detections in the {view} view: need at least 2, found {found}")]
    NotEnoughDetections { view: View, found: usize },

    /// All confident detections of a view are on one pixel, so there is no scale to normalize by.
    #[error("all confident detections in the {view} view are on the same pixel")]
    DetectionsOnOnePixel { view: View },

    /// The four views must list the same lights in the same order.
    #[error("views have different lengths: front {front}, right {right}, back {back}, left {left}")]
    LengthMismatch {
        front: usize,
        right: usize,
        back: usize,
        left: usize,
    },

    /// Unconfident positions at the start or end can only be extrapolated from two consecutive
    /// confident positions next to them.
    #[error(
        "cannot extrapolate {unconfident} unconfident position(s) at an end of the chain: need 2 consecutive confident positions next to them, found {confident}"
    )]
    NotEnoughToExtrapolate {
        unconfident: usize,
        confident: usize,
    },

    /// A detection is beyond [`MAX_PIXEL_COORDINATE`]. It is reported even when the detection
    /// is not confident, because such a value is a sign of damaged data.
    #[error(
        "light {light} in the {view} view is at pixel ({x}, {y}), beyond the largest accepted pixel coordinate, {MAX_PIXEL_COORDINATE}"
    )]
    PixelOutOfRange {
        view: View,
        light: usize,
        x: usize,
        y: usize,
    },

    /// Merging the four views gave no confident position: no light was seen both from the front
    /// or back and from the right or left, so no light has a 3D position. Each light needs a view
    /// of its x axis (front or back) and of its z axis (right or left).
    #[error(
        "no light has a 3D position: a light must be seen both from the front or back and from the right or left, and none of the {lights} lights was seen both ways"
    )]
    NoConfidentPosition { lights: usize },
}
