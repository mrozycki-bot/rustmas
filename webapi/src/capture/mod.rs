//! Capturing light positions: in a session, a client takes pictures of the lights while the
//! backend drives them, finds them in the pictures and computes their positions. The protocol and
//! the API are described in `webapi/CAPTURE_API.md`.

mod error;
mod lights;
mod logic;
mod protocol;
mod review;
mod service;
mod storage;
#[cfg(test)]
pub mod tests;

pub use error::CaptureError;
pub use logic::Logic;
pub use service::service;
