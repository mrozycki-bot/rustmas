//! Capturing light positions through the capture API (`webapi/CAPTURE_API.md`), independent of
//! the terminal and of the camera library: frontends (the configurator, the phone app) bring a
//! camera and a person through the [`Rig`] trait, and are told what happens through [`Event`]s.
//!
//! Two layers: [`types`] needs only `serde` and `webapi-model`, so that a WebAssembly UI can use
//! it with `default-features = false`; the driver itself is behind the default feature `runtime`.

#![allow(async_fn_in_trait)]

pub mod types;

pub use types::*;

#[cfg(feature = "runtime")]
mod api;
#[cfg(feature = "runtime")]
mod cancel;
#[cfg(feature = "runtime")]
mod capture;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
mod tests;

#[cfg(feature = "runtime")]
pub use {
    api::{ApiResult, Backend, Failure, PendingUpload, SHORT_RETRIES, explain, failure, retry},
    cancel::Cancel,
    capture::{Capture, Rig, Shot, Stop},
};
