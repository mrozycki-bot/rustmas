//! What the web UI and the phone app share for reviewing the detections of a capture and for marking
//! the trunk: a picture which can be panned and zoomed, and which light is where on it.
//!
//! The texts and the styles are those of the application: it draws the marks, and styles `.canvas`,
//! `.marks` and `.zoom-buttons` of the [`Canvas`].

mod canvas;
mod geometry;

pub use canvas::{Canvas, CanvasProps, picture_url};
pub use geometry::{
    Change, Mark, Viewport, change_for, light_at, mark_of, nearest_light, pixel_at, step_light,
};
