//! Capturing light positions: in a session, a client takes pictures of the lights while the
//! backend drives them, finds them in the pictures and computes their positions. The protocol and
//! the API are described in `webapi/CAPTURE_API.md`.

mod error;
mod import;
mod lights;
mod logic;
mod protocol;
mod recalculation;
mod review;
mod service;
mod storage;
#[cfg(test)]
pub mod tests;

pub use error::CaptureError;
pub use import::import_points;
pub use logic::{Logic, RequestedPicture};
pub use service::service;
