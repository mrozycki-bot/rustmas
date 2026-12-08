use actix_web::http::StatusCode;

use super::storage::StorageError;
use crate::points::ReplaceError;

/// Why a capture request failed.
#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("{0}")]
    InvalidInput(String),

    #[error("{0}")]
    NotFound(String),

    /// The request doesn't fit the state: the wrong step, an inactive session and the like.
    #[error("{0}")]
    Conflict(String),

    #[error("the body is too large")]
    TooLarge,

    #[error("{0}")]
    UnsupportedPicture(String),

    /// The request is fine as such, but the data it brings or needs can't be used.
    #[error("{0}")]
    Unprocessable(String),

    #[error("{0}")]
    LightsUnreachable(String),

    #[error("{0}")]
    Internal(String),

    #[error(transparent)]
    Replace(#[from] ReplaceError),
}

impl CaptureError {
    /// The HTTP status to answer with. Errors from replacing points have their own.
    pub fn status(&self) -> StatusCode {
        match self {
            CaptureError::InvalidInput(_) => StatusCode::BAD_REQUEST,
            CaptureError::NotFound(_) => StatusCode::NOT_FOUND,
            CaptureError::Conflict(_) => StatusCode::CONFLICT,
            CaptureError::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            CaptureError::UnsupportedPicture(_) => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            CaptureError::Unprocessable(_) => StatusCode::UNPROCESSABLE_ENTITY,
            CaptureError::LightsUnreachable(_) => StatusCode::SERVICE_UNAVAILABLE,
            CaptureError::Internal(_) | CaptureError::Replace(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        }
    }
}

impl From<StorageError> for CaptureError {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::NoSuchSession | StorageError::NoSuchPicture => {
                CaptureError::NotFound(error.to_string())
            }
            StorageError::Damaged(_) => CaptureError::Unprocessable(error.to_string()),
            StorageError::Io { .. } => CaptureError::Internal(error.to_string()),
        }
    }
}
