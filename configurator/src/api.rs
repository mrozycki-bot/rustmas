//! The backend as the configurator sees it: the driver's, with the terminal added.

use rustmas_capture_driver::ApiResult;
pub use rustmas_capture_driver::{Backend, Failure, SHORT_RETRIES, explain, failure};

use crate::console::Ui;

/// Sends a request which is safe to repeat, again if it gets no answer, a limited number of times.
pub async fn retry<B: Backend, T>(
    api: &B,
    ui: &mut Ui,
    attempts: u32,
    send: impl AsyncFn(&B) -> ApiResult<T>,
) -> ApiResult<T> {
    rustmas_capture_driver::retry(
        api,
        |error| ui.warn(format!("{error}. Trying again...")),
        attempts,
        send,
    )
    .await
}
