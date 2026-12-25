use actix_web::http::StatusCode;
use webapi_model::capture::{CaptureErrorDetail, CaptureView};

use super::storage::StorageError;
use crate::points::{ReplaceError, StoreError};

fn views_list(views: &[CaptureView]) -> String {
    views
        .iter()
        .map(|view| view.name())
        .collect::<Vec<_>>()
        .join(", ")
}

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

    /// One or more views of the session do not have a completed attempt yet.
    #[error("missing completed views: {}", views_list(.0))]
    MissingViews(Vec<CaptureView>),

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
    /// The HTTP status to answer with.
    pub fn status(&self) -> StatusCode {
        match self {
            CaptureError::InvalidInput(_) => StatusCode::BAD_REQUEST,
            CaptureError::NotFound(_) => StatusCode::NOT_FOUND,
            CaptureError::Conflict(_) => StatusCode::CONFLICT,
            CaptureError::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            CaptureError::UnsupportedPicture(_) => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            CaptureError::MissingViews(_) | CaptureError::Unprocessable(_) => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            CaptureError::LightsUnreachable(_) => StatusCode::SERVICE_UNAVAILABLE,
            CaptureError::Replace(ReplaceError::LightsReserved) => StatusCode::CONFLICT,
            CaptureError::Replace(ReplaceError::Store(StoreError::Invalid(_))) => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            CaptureError::Internal(_)
            | CaptureError::Replace(ReplaceError::Store(StoreError::Database(_))) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        }
    }

    /// Optional machine-readable error payload included alongside `"error"`.
    pub fn detail(&self) -> Option<CaptureErrorDetail> {
        match self {
            CaptureError::MissingViews(views) => Some(CaptureErrorDetail::MissingViews {
                views: views.clone(),
            }),
            _ => None,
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
