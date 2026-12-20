//! What the capture and points services share.

use std::future::Future;

use actix_web::{HttpResponse, error::InternalError, http::StatusCode, web};
use serde::Serialize;
use serde_json::json;

/// An error in the form the API reports errors in.
pub fn error_response(status: StatusCode, message: impl ToString) -> HttpResponse {
    HttpResponse::build(status).json(json!({ "error": message.to_string() }))
}

#[derive(Serialize)]
struct StructuredError<'a, D: Serialize> {
    error: String,
    #[serde(flatten)]
    detail: &'a D,
}

/// An error with machine-readable fields flattened alongside `"error"`.
pub fn structured_error_response(
    status: StatusCode,
    message: impl ToString,
    detail: &impl Serialize,
) -> HttpResponse {
    HttpResponse::build(status).json(StructuredError {
        error: message.to_string(),
        detail,
    })
}

/// Reports JSON bodies which cannot be read like other errors.
pub fn json_config() -> web::JsonConfig {
    web::JsonConfig::default().error_handler(|error, _request| {
        let status = actix_web::ResponseError::status_code(&error);
        let response = error_response(status, &error);
        InternalError::from_response(error, response).into()
    })
}

/// Runs a change in a task of its own, so that it is carried out completely even if the client
/// disconnects, which drops the future of the handler. `Err` if the task panicked.
pub async fn detached<T: Send + 'static>(
    change: impl Future<Output = T> + Send + 'static,
) -> Result<T, String> {
    tokio::spawn(change).await.map_err(|e| {
        log::error!("A request failed unexpectedly: {e}");
        "the request failed unexpectedly, see the log of the backend".to_owned()
    })
}

/// Runs blocking work, such as file access, away from the threads which serve requests.
/// `Err` if the work panicked.
pub async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|e| {
        log::error!("Blocking work failed unexpectedly: {e}");
        "the request failed unexpectedly, see the log of the backend".to_owned()
    })
}
