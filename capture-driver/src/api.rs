//! The backend as the driver sees it, and what to make of its errors.

use std::time::Duration;

use rustmas_webapi_client::capture::{CaptureClient, CaptureClientError, PendingLightUpload};
use webapi_model::capture::{
    CapturePicture, CaptureSessionList, CaptureSessionStatus, CaptureStepResponse, CaptureView,
    CaptureViewDetections, CenterPointsRequest, CreateCaptureSessionRequest, ReplacePointsResponse,
};

pub type ApiResult<T> = Result<T, CaptureClientError>;

/// A light picture upload whose response headers have arrived, so the lights for the next step
/// may already be ready while the backend finishes processing this picture.
pub trait PendingUpload {
    /// Whether the backend reported in the response headers that the lights for the next step are
    /// ready.
    fn lights_ready(&self) -> bool;
    /// Waits for the backend to finish processing the uploaded picture.
    async fn finish(self) -> ApiResult<CaptureStepResponse>;
}

impl PendingUpload for PendingLightUpload {
    fn lights_ready(&self) -> bool {
        PendingLightUpload::lights_ready(self)
    }

    async fn finish(self) -> ApiResult<CaptureStepResponse> {
        PendingLightUpload::finish(self).await
    }
}

/// The calls of the capture API, so that tests can stand in for the backend.
pub trait Backend: Clone {
    type Upload: PendingUpload;

    async fn list_sessions(&self) -> ApiResult<CaptureSessionList>;
    async fn create_session(
        &self,
        session: &CreateCaptureSessionRequest,
    ) -> ApiResult<CaptureSessionStatus>;
    async fn session_status(&self, id: &str) -> ApiResult<CaptureSessionStatus>;
    async fn activate_session(&self, id: &str) -> ApiResult<CaptureSessionStatus>;
    async fn release_session(&self, id: &str) -> ApiResult<()>;
    async fn delete_session(&self, id: &str) -> ApiResult<()>;
    async fn aim(&self, id: &str, view: CaptureView) -> ApiResult<CaptureSessionStatus>;
    async fn start_view(&self, id: &str, view: CaptureView) -> ApiResult<CaptureStepResponse>;
    async fn sync_view(&self, id: &str, view: CaptureView) -> ApiResult<CaptureStepResponse>;
    /// Changes of an attempt name it, so that they are never applied to another one.
    /// Resolves as soon as response headers arrive so the next picture can be taken while the
    /// backend finishes processing this one.
    async fn start_upload_light(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        picture: CapturePicture,
        attempt: u32,
        bytes: Vec<u8>,
    ) -> ApiResult<Self::Upload>;
    async fn skip_light(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        attempt: u32,
    ) -> ApiResult<CaptureStepResponse>;
    async fn retake_light(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        attempt: u32,
    ) -> ApiResult<CaptureStepResponse>;
    async fn upload_reference(
        &self,
        id: &str,
        view: CaptureView,
        attempt: u32,
        bytes: Vec<u8>,
    ) -> ApiResult<CaptureStepResponse>;
    async fn detections(&self, id: &str, view: CaptureView) -> ApiResult<CaptureViewDetections>;
    async fn result_csv(&self, id: &str) -> ApiResult<Vec<u8>>;
    async fn apply_session(&self, id: &str) -> ApiResult<ReplacePointsResponse>;
    async fn center_points(&self, offset: &CenterPointsRequest)
    -> ApiResult<ReplacePointsResponse>;
    async fn active_points(&self) -> ApiResult<Vec<(f32, f32, f32)>>;
}

impl Backend for CaptureClient {
    type Upload = PendingLightUpload;

    async fn list_sessions(&self) -> ApiResult<CaptureSessionList> {
        self.list_sessions().await
    }

    async fn create_session(
        &self,
        session: &CreateCaptureSessionRequest,
    ) -> ApiResult<CaptureSessionStatus> {
        self.create_session(session).await
    }

    async fn session_status(&self, id: &str) -> ApiResult<CaptureSessionStatus> {
        self.session_status(id).await
    }

    async fn activate_session(&self, id: &str) -> ApiResult<CaptureSessionStatus> {
        self.activate_session(id).await
    }

    async fn release_session(&self, id: &str) -> ApiResult<()> {
        self.release_session(id).await
    }

    async fn delete_session(&self, id: &str) -> ApiResult<()> {
        self.delete_session(id).await
    }

    async fn aim(&self, id: &str, view: CaptureView) -> ApiResult<CaptureSessionStatus> {
        self.aim(id, view).await
    }

    async fn start_view(&self, id: &str, view: CaptureView) -> ApiResult<CaptureStepResponse> {
        self.start_view(id, view).await
    }

    async fn sync_view(&self, id: &str, view: CaptureView) -> ApiResult<CaptureStepResponse> {
        self.sync_view(id, view).await
    }

    async fn start_upload_light(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        picture: CapturePicture,
        attempt: u32,
        bytes: Vec<u8>,
    ) -> ApiResult<Self::Upload> {
        self.start_upload_light(id, view, index, picture, Some(attempt), bytes)
            .await
    }

    async fn skip_light(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        attempt: u32,
    ) -> ApiResult<CaptureStepResponse> {
        self.skip_light(id, view, index, Some(attempt)).await
    }

    async fn retake_light(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        attempt: u32,
    ) -> ApiResult<CaptureStepResponse> {
        self.retake_light(id, view, index, Some(attempt)).await
    }

    async fn upload_reference(
        &self,
        id: &str,
        view: CaptureView,
        attempt: u32,
        bytes: Vec<u8>,
    ) -> ApiResult<CaptureStepResponse> {
        self.upload_reference(id, view, Some(attempt), bytes).await
    }

    async fn detections(&self, id: &str, view: CaptureView) -> ApiResult<CaptureViewDetections> {
        self.detections(id, view).await
    }

    async fn result_csv(&self, id: &str) -> ApiResult<Vec<u8>> {
        self.result_csv(id).await
    }

    async fn apply_session(&self, id: &str) -> ApiResult<ReplacePointsResponse> {
        self.apply_session(id).await
    }

    async fn center_points(
        &self,
        offset: &CenterPointsRequest,
    ) -> ApiResult<ReplacePointsResponse> {
        self.center_points(offset).await
    }

    async fn active_points(&self) -> ApiResult<Vec<(f32, f32, f32)>> {
        self.active_points().await
    }
}

/// What a failed request calls for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The backend hasn't answered: it, or something on the way to it, may do so later.
    Unreachable,
    /// The backend has answered with this status, which depending on the request and the state
    /// may be overcome.
    Refused(u16),
    /// Repeating the request cannot help.
    Hopeless,
}

pub fn failure(error: &CaptureClientError) -> Failure {
    match error {
        CaptureClientError::NoAnswer(_) => Failure::Unreachable,
        CaptureClientError::Api { status, .. } => match status {
            408 | 429 | 502 | 504 => Failure::Unreachable,
            400 | 409 | 413 | 415 | 422 | 500 | 503 => Failure::Refused(*status),
            _ => Failure::Hopeless,
        },
        // A proxy which cannot reach the backend or doesn't let a picture through, or an answer
        // which got garbled.
        CaptureClientError::Unexpected { status, .. } => match status {
            413 => Failure::Refused(413),
            200..=299 | 408 | 429 | 500.. => Failure::Unreachable,
            _ => Failure::Hopeless,
        },
        CaptureClientError::InvalidSessionId(_) => Failure::Hopeless,
    }
}

/// An error with advice where there is some.
pub fn explain(error: &CaptureClientError) -> String {
    match error {
        CaptureClientError::Api { status: 413, .. }
        | CaptureClientError::Unexpected { status: 413, .. } => format!(
            "{error}. A reverse proxy in front of the backend may need a higher limit for request \
             bodies (for nginx: client_max_body_size 15m)"
        ),
        CaptureClientError::Unexpected { status, .. } if *status < 500 => {
            format!("{error}. Check that the server address is that of the Rustmas backend")
        }
        error => error.to_string(),
    }
}

/// How often [`retry`] tries a request which gets no answer.
pub const SHORT_RETRIES: u32 = 3;

/// Sends a request which is safe to repeat, again if it gets no answer, a limited number of times.
/// For when there is nothing yet which giving up would lose.
pub async fn retry<B: Backend, T>(
    api: &B,
    mut warn: impl FnMut(String),
    attempts: u32,
    send: impl AsyncFn(&B) -> ApiResult<T>,
) -> ApiResult<T> {
    let mut attempt = 1;
    loop {
        match send(api).await {
            Err(error) if failure(&error) == Failure::Unreachable && attempt < attempts => {
                warn(error.to_string());
                tokio::time::sleep(Duration::from_secs(attempt.into())).await;
                attempt += 1;
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_classified() {
        let api = |status| CaptureClientError::Api {
            status,
            message: String::new(),
            detail: None,
        };
        let unexpected = |status| CaptureClientError::Unexpected {
            status,
            detail: String::new(),
        };
        assert_eq!(
            failure(&CaptureClientError::NoAnswer(String::new())),
            Failure::Unreachable
        );
        for status in [400, 409, 413, 415, 422, 500, 503] {
            assert_eq!(failure(&api(status)), Failure::Refused(status));
        }
        assert_eq!(failure(&unexpected(413)), Failure::Refused(413));
        for status in [404, 405] {
            assert_eq!(failure(&api(status)), Failure::Hopeless);
        }
        // From a proxy.
        for status in [200, 500, 502, 503, 504] {
            assert_eq!(failure(&unexpected(status)), Failure::Unreachable);
        }
        for status in [301, 401, 404] {
            assert_eq!(failure(&unexpected(status)), Failure::Hopeless);
        }
    }
}
