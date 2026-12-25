//! Client of the light capture API, which is described in `webapi/CAPTURE_API.md`.
//!
//! Nothing is retried here. The errors tell apart what a caller needs to know to decide that:
//! whether the backend answered at all, and what it said.

use std::time::Duration;

use reqwest::{Method, RequestBuilder, header};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use url::Url;
use webapi_model::capture::{
    CaptureDetailsRequest, CaptureErrorDetail, CaptureLightsRequest, CaptureOffset, CapturePicture,
    CaptureRecalculateRequest, CaptureRecalculationSource, CaptureResult, CaptureSessionList,
    CaptureSessionStatus, CaptureStepResponse, CaptureTrunkRequest, CaptureView,
    CaptureViewDetections, CreateCaptureSessionRequest, ReplacePointsResponse,
};

/// How much of an unexpected answer is quoted in an error.
const QUOTED_CHARACTERS: usize = 200;

const EARLY_LIGHTS_HEADER: &str = "x-early-lights";
const LIGHTS_READY_HEADER: &str = "x-lights-ready";

/// A light picture upload whose response headers have arrived. When [`Self::lights_ready`] is
/// `true`, the backend has already switched the lights for the next step and the caller can take
/// the next picture while awaiting [`Self::finish`].
pub struct PendingLightUpload {
    lights_ready: bool,
    response: reqwest::Response,
}

impl PendingLightUpload {
    /// Whether the backend reported in the response headers that the lights for the next step are
    /// ready.
    pub fn lights_ready(&self) -> bool {
        self.lights_ready
    }

    /// Waits for the backend to finish processing the uploaded picture and returns its response.
    pub async fn finish(self) -> Result<CaptureStepResponse> {
        let no_answer = |e: reqwest::Error| CaptureClientError::NoAnswer(e.to_string());
        let status = self.response.status().as_u16();
        let body = self.response.bytes().await.map_err(no_answer)?.to_vec();
        // A streaming 200 OK response may still report an error in its body if processing failed
        // after headers were flushed.
        if let Ok(ErrorBody { error, extra }) = serde_json::from_slice::<ErrorBody>(&body) {
            let error_status = extra
                .get("status")
                .and_then(|value| value.as_u64())
                .and_then(|value| u16::try_from(value).ok())
                .unwrap_or(500);
            let detail = extra
                .contains_key("code")
                .then(|| {
                    serde_json::from_value::<CaptureErrorDetail>(serde_json::Value::Object(extra))
                        .ok()
                })
                .flatten();
            return Err(CaptureClientError::Api {
                status: error_status,
                message: error,
                detail,
            });
        }
        serde_json::from_slice(&body).map_err(|_| unexpected(status, &body))
    }
}

/// How long to wait for the answer to a request. Has no effect in a browser.
#[derive(Debug, Clone, Copy)]
pub struct CaptureTimeouts {
    /// For most requests. Setting the lights alone can take 11 seconds, and a request may wait for
    /// an earlier one.
    pub request: Duration,
    /// For uploading the pictures of a light.
    pub upload: Duration,
    /// For requests which can take long on a Raspberry Pi: the reference picture (which waits for
    /// the disk), applying and centring (which load the animation), and listing and deleting
    /// sessions with many pictures.
    pub slow: Duration,
}

impl Default for CaptureTimeouts {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(30),
            upload: Duration::from_secs(60),
            slow: Duration::from_secs(5 * 60),
        }
    }
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CaptureClientError {
    /// No complete answer has arrived. The backend may or may not have carried out the request.
    #[error("no answer from the backend: {0}")]
    NoAnswer(String),

    /// The backend refused the request or failed, and said why.
    #[error("{message} (HTTP {status})")]
    Api {
        status: u16,
        message: String,
        detail: Option<CaptureErrorDetail>,
    },

    /// An answer which doesn't come from the capture API, for example the error page of a proxy or
    /// a page of some other server.
    #[error("unexpected answer (HTTP {status}): {detail}")]
    Unexpected { status: u16, detail: String },

    #[error("{0:?} is not a session ID")]
    InvalidSessionId(String),
}

type Result<T> = std::result::Result<T, CaptureClientError>;

#[derive(Deserialize)]
struct ErrorBody {
    error: String,
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone)]
pub struct CaptureClient {
    base: Url,
    client: reqwest::Client,
    timeouts: CaptureTimeouts,
}

impl CaptureClient {
    /// `server` is the address of the backend, for example `http://localhost:8081/`, or the
    /// `api/` address of the nginx setup. A missing slash at its end is added.
    pub fn new(server: Url) -> Result<Self> {
        Self::with_timeouts(server, CaptureTimeouts::default())
    }

    pub fn with_timeouts(mut server: Url, timeouts: CaptureTimeouts) -> Result<Self> {
        if !server.path().ends_with('/') {
            let path = format!("{}/", server.path());
            server.set_path(&path);
        }
        let builder = reqwest::Client::builder();
        // A redirected POST may turn into a GET, whose answer would be taken for success.
        #[cfg(not(target_arch = "wasm32"))]
        let builder = builder
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10));
        let client = builder
            .build()
            .map_err(|e| CaptureClientError::NoAnswer(e.to_string()))?;
        Ok(Self {
            base: server,
            client,
            timeouts,
        })
    }

    pub fn server(&self) -> &Url {
        &self.base
    }

    pub async fn list_sessions(&self) -> Result<CaptureSessionList> {
        let request = self.request(Method::GET, "capture/sessions/", self.timeouts.slow)?;
        json(request).await
    }

    /// Creates a session, which is active then.
    pub async fn create_session(
        &self,
        session: &CreateCaptureSessionRequest,
    ) -> Result<CaptureSessionStatus> {
        let request = self.request(Method::POST, "capture/sessions/", self.timeouts.request)?;
        json(with_json(request, session)).await
    }

    pub async fn session_status(&self, id: &str) -> Result<CaptureSessionStatus> {
        self.session_request(Method::GET, id, "", self.timeouts.request)
            .await
    }

    pub async fn activate_session(&self, id: &str) -> Result<CaptureSessionStatus> {
        self.session_request(Method::POST, id, "activate/", self.timeouts.request)
            .await
    }

    pub async fn release_session(&self, id: &str) -> Result<()> {
        self.session_request(Method::POST, id, "release/", self.timeouts.request)
            .await
    }

    pub async fn delete_session(&self, id: &str) -> Result<()> {
        self.session_request(Method::POST, id, "delete/", self.timeouts.slow)
            .await
    }

    /// Changes the name or the description. Safe to repeat, like the following ones.
    pub async fn set_details(
        &self,
        id: &str,
        request: &CaptureDetailsRequest,
    ) -> Result<CaptureSessionStatus> {
        let http = self.session_path(Method::POST, id, "details/", self.timeouts.request)?;
        json(with_json(http, request)).await
    }

    /// Sets what is subtracted from the positions.
    pub async fn set_offset(
        &self,
        id: &str,
        offset: CaptureOffset,
    ) -> Result<CaptureSessionStatus> {
        let http = self.session_path(Method::POST, id, "offset/", self.timeouts.request)?;
        json(with_json(http, &offset)).await
    }

    /// Deletes the pictures of a session, which keeps its positions. There is no undo.
    pub async fn delete_pictures(&self, id: &str) -> Result<CaptureSessionStatus> {
        self.session_request(Method::POST, id, "pictures/delete/", self.timeouts.slow)
            .await
    }

    /// Archives a session, which can't be changed or applied then, or takes it back.
    pub async fn set_archived(&self, id: &str, archived: bool) -> Result<CaptureSessionStatus> {
        let path = if archived { "archive/" } else { "unarchive/" };
        self.session_request(Method::POST, id, path, self.timeouts.request)
            .await
    }

    pub async fn aim(&self, id: &str, view: CaptureView) -> Result<CaptureSessionStatus> {
        let path = format!("views/{view}/aim/");
        self.session_request(Method::POST, id, &path, self.timeouts.request)
            .await
    }

    pub async fn start_view(&self, id: &str, view: CaptureView) -> Result<CaptureStepResponse> {
        let path = format!("views/{view}/start/");
        self.session_request(Method::POST, id, &path, self.timeouts.request)
            .await
    }

    pub async fn sync_view(&self, id: &str, view: CaptureView) -> Result<CaptureStepResponse> {
        let path = format!("views/{view}/sync/");
        self.session_request(Method::POST, id, &path, self.timeouts.request)
            .await
    }

    /// Uploads the off or on picture of a light, as JPEG or PNG. Like the other changes of an
    /// attempt, it is refused if `attempt` is given and isn't the one being captured.
    pub async fn upload_light(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        picture: CapturePicture,
        attempt: Option<u32>,
        bytes: Vec<u8>,
    ) -> Result<CaptureStepResponse> {
        let picture = picture_name(picture);
        let path = format!("views/{view}/lights/{index}/{picture}/");
        let request = self.session_path(Method::POST, id, &path, self.timeouts.upload)?;
        json(with_picture(naming(request, attempt), bytes)).await
    }

    /// Like [`Self::upload_light`], but asks the backend to switch the lights and flush `200 OK`
    /// headers before processing the picture. Resolves as soon as response headers arrive (or with
    /// an error if the request was refused before headers were sent).
    pub async fn start_upload_light(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        picture: CapturePicture,
        attempt: Option<u32>,
        bytes: Vec<u8>,
    ) -> Result<PendingLightUpload> {
        let picture = picture_name(picture);
        let path = format!("views/{view}/lights/{index}/{picture}/");
        let request = self.session_path(Method::POST, id, &path, self.timeouts.upload)?;
        let request =
            with_picture(naming(request, attempt), bytes).header(EARLY_LIGHTS_HEADER, "1");
        let no_answer = |e: reqwest::Error| CaptureClientError::NoAnswer(e.to_string());
        let response = request.send().await.map_err(no_answer)?;
        let status = response.status();
        if !status.is_success() {
            let body = response.bytes().await.map_err(no_answer)?.to_vec();
            return Err(parse_error_body(status.as_u16(), &body));
        }
        let lights_ready = response
            .headers()
            .get(LIGHTS_READY_HEADER)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.eq_ignore_ascii_case("true"));
        Ok(PendingLightUpload {
            lights_ready,
            response,
        })
    }

    /// Records a light as not detected and moves on to the next one.
    pub async fn skip_light(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        attempt: Option<u32>,
    ) -> Result<CaptureStepResponse> {
        let path = format!("views/{view}/lights/{index}/skip/");
        let request = self.session_path(Method::POST, id, &path, self.timeouts.request)?;
        json(without_content(naming(request, attempt))).await
    }

    /// Goes back to the off picture of a light whose off or on picture is expected, so that both
    /// are taken anew. Safe to repeat.
    pub async fn retake_light(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        attempt: Option<u32>,
    ) -> Result<CaptureStepResponse> {
        let path = format!("views/{view}/lights/{index}/retake/");
        let request = self.session_path(Method::POST, id, &path, self.timeouts.request)?;
        json(without_content(naming(request, attempt))).await
    }

    pub async fn upload_reference(
        &self,
        id: &str,
        view: CaptureView,
        attempt: Option<u32>,
        bytes: Vec<u8>,
    ) -> Result<CaptureStepResponse> {
        let path = format!("views/{view}/reference/");
        let request = self.session_path(Method::POST, id, &path, self.timeouts.slow)?;
        json(with_picture(naming(request, attempt), bytes)).await
    }

    /// The detections of the latest completed attempt of a view.
    pub async fn detections(&self, id: &str, view: CaptureView) -> Result<CaptureViewDetections> {
        let path = format!("views/{view}/detections/");
        self.session_request(Method::GET, id, &path, self.timeouts.upload)
            .await
    }

    /// Rejects detections of the latest completed attempt of a view, which are then treated as
    /// not found. Safe to repeat. Answers with the detections as they are now.
    pub async fn reject_lights(
        &self,
        id: &str,
        view: CaptureView,
        request: &CaptureLightsRequest,
    ) -> Result<CaptureViewDetections> {
        let path = format!("views/{view}/reject/");
        let http = self.session_path(Method::POST, id, &path, self.timeouts.upload)?;
        json(with_json(http, request)).await
    }

    /// Takes back the rejection of detections. Safe to repeat.
    pub async fn restore_lights(
        &self,
        id: &str,
        view: CaptureView,
        request: &CaptureLightsRequest,
    ) -> Result<CaptureViewDetections> {
        let path = format!("views/{view}/restore/");
        let http = self.session_path(Method::POST, id, &path, self.timeouts.upload)?;
        json(with_json(http, request)).await
    }

    /// Marks the trunk of the tree in the pictures of the latest completed attempt of a view, or
    /// removes the mark. Safe to repeat.
    pub async fn mark_trunk(
        &self,
        id: &str,
        view: CaptureView,
        request: &CaptureTrunkRequest,
    ) -> Result<CaptureViewDetections> {
        let path = format!("views/{view}/trunk/");
        let http = self.session_path(Method::POST, id, &path, self.timeouts.upload)?;
        json(with_json(http, request)).await
    }

    /// The reference picture of a view without marks, as uploaded: its bytes and content type.
    pub async fn reference_raw(&self, id: &str, view: CaptureView) -> Result<(String, Vec<u8>)> {
        let path = format!("views/{view}/reference/raw/");
        let request = self.session_path(Method::GET, id, &path, self.timeouts.slow)?;
        let (status, content_type, body) = send(request).await?;
        // Whatever else answers with success must not be taken for a picture.
        if content_type.starts_with("image/") {
            Ok((content_type, body))
        } else {
            Err(unexpected(status, &body))
        }
    }

    /// The saved off or on picture of a light, as uploaded: its bytes and content type. Of the
    /// latest attempt of the view, or of `attempt`, which may also be the latest completed one.
    pub async fn light_picture(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        picture: CapturePicture,
        attempt: Option<u32>,
    ) -> Result<(String, Vec<u8>)> {
        let picture = picture_name(picture);
        let path = format!("views/{view}/lights/{index}/{picture}/");
        let request = self.session_path(Method::GET, id, &path, self.timeouts.slow)?;
        let (status, content_type, body) = send(naming(request, attempt)).await?;
        // Whatever else answers with success must not be taken for a picture.
        if content_type.starts_with("image/") {
            Ok((content_type, body))
        } else {
            Err(unexpected(status, &body))
        }
    }

    /// The address of [`CaptureClient::reference_raw`], for a browser to show it. With `attempt`,
    /// browsers may keep the picture.
    pub fn reference_raw_url(
        &self,
        id: &str,
        view: CaptureView,
        attempt: Option<u32>,
    ) -> Result<String> {
        self.picture_url(id, &format!("views/{view}/reference/raw/"), attempt)
    }

    /// The address of [`CaptureClient::light_picture`], for a browser to show it.
    pub fn light_picture_url(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        picture: CapturePicture,
        attempt: Option<u32>,
    ) -> Result<String> {
        let picture = picture_name(picture);
        let path = format!("views/{view}/lights/{index}/{picture}/");
        self.picture_url(id, &path, attempt)
    }

    fn picture_url(&self, id: &str, path: &str, attempt: Option<u32>) -> Result<String> {
        let request = self.session_path(Method::GET, id, path, self.timeouts.slow)?;
        let request = naming(request, attempt)
            .build()
            .map_err(|e| CaptureClientError::NoAnswer(e.to_string()))?;
        Ok(request.url().to_string())
    }

    /// The computed positions, as JSON. A light without a position is at `(-1, -1, -1)`.
    pub async fn result(&self, id: &str) -> Result<CaptureResult> {
        self.session_request(Method::GET, id, "result/", self.timeouts.upload)
            .await
    }

    /// Computes the positions again with the current algorithms. From the detections, the answer comes
    /// when that is done, from the pictures when it has started: the status and the list tell more.
    pub async fn recalculate(
        &self,
        id: &str,
        from: CaptureRecalculationSource,
    ) -> Result<CaptureSessionStatus> {
        let request = self
            .session_path(Method::POST, id, "recalculate/", self.timeouts.upload)?
            .json(&CaptureRecalculateRequest { from });
        json(request).await
    }

    /// Stops finding the lights again in the pictures, which has changed nothing then.
    pub async fn cancel_recalculation(&self, id: &str) -> Result<CaptureSessionStatus> {
        self.session_request(
            Method::POST,
            id,
            "recalculate/cancel/",
            self.timeouts.upload,
        )
        .await
    }

    /// The computed positions, as a points file.
    pub async fn result_csv(&self, id: &str) -> Result<Vec<u8>> {
        let request = self.session_path(Method::GET, id, "result/csv/", self.timeouts.upload)?;
        let (status, content_type, body) = send(request).await?;
        // Whatever else answers with success must not end up in a points file.
        if content_type.starts_with("text/csv") {
            Ok(body)
        } else {
            Err(unexpected(status, &body))
        }
    }

    pub async fn apply_session(&self, id: &str) -> Result<ReplacePointsResponse> {
        self.session_request(Method::POST, id, "apply/", self.timeouts.slow)
            .await
    }

    fn request(&self, method: Method, path: &str, timeout: Duration) -> Result<RequestBuilder> {
        let url = self
            .base
            .join(path)
            .map_err(|e| CaptureClientError::NoAnswer(format!("invalid server address: {e}")))?;
        let request = self.client.request(method, url);
        #[cfg(not(target_arch = "wasm32"))]
        let request = request.timeout(timeout);
        #[cfg(target_arch = "wasm32")]
        let _ = timeout;
        Ok(request)
    }

    /// A request about a session, `path` being relative to it.
    fn session_path(
        &self,
        method: Method,
        id: &str,
        path: &str,
        timeout: Duration,
    ) -> Result<RequestBuilder> {
        // It becomes part of the path, where for example `..` would address something else.
        let valid = !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !valid {
            return Err(CaptureClientError::InvalidSessionId(id.to_owned()));
        }
        self.request(method, &format!("capture/sessions/{id}/{path}"), timeout)
    }

    /// A request about a session which sends nothing.
    async fn session_request<T: DeserializeOwned>(
        &self,
        method: Method,
        id: &str,
        path: &str,
        timeout: Duration,
    ) -> Result<T> {
        let mut request = self.session_path(method.clone(), id, path, timeout)?;
        if method == Method::POST {
            request = without_content(request);
        }
        json(request).await
    }
}

/// Names the attempt a change is meant for, if the caller does.
/// The path segment of a picture of a light.
fn picture_name(picture: CapturePicture) -> &'static str {
    match picture {
        CapturePicture::Off => "off",
        CapturePicture::On => "on",
    }
}

fn naming(request: RequestBuilder, attempt: Option<u32>) -> RequestBuilder {
    match attempt {
        Some(attempt) => request.query(&[("attempt", attempt)]),
        None => request,
    }
}

/// For a POST which sends nothing. reqwest leaves its length out, even with an empty body, and
/// the backend refuses such a request over HTTP/1.0, which a proxy in front of it may talk.
fn without_content(request: RequestBuilder) -> RequestBuilder {
    request.header(header::CONTENT_LENGTH, 0).body(Vec::new())
}

fn with_json(request: RequestBuilder, body: &impl Serialize) -> RequestBuilder {
    request.json(body)
}

fn with_picture(request: RequestBuilder, bytes: Vec<u8>) -> RequestBuilder {
    request
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(bytes)
}

/// Sends a request and reads the whole answer. Returns the status, content type and body of a
/// successful one.
async fn send(request: RequestBuilder) -> Result<(u16, String, Vec<u8>)> {
    let no_answer = |e: reqwest::Error| CaptureClientError::NoAnswer(e.to_string());
    let response = request.send().await.map_err(no_answer)?;
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let body = response.bytes().await.map_err(no_answer)?.to_vec();
    if status.is_success() {
        return Ok((status.as_u16(), content_type, body));
    }
    Err(parse_error_body(status.as_u16(), &body))
}

fn parse_error_body(status: u16, body: &[u8]) -> CaptureClientError {
    match serde_json::from_slice::<ErrorBody>(body) {
        Ok(ErrorBody { error, extra }) => {
            let detail = extra
                .contains_key("code")
                .then(|| {
                    serde_json::from_value::<CaptureErrorDetail>(serde_json::Value::Object(extra))
                        .ok()
                })
                .flatten();
            CaptureClientError::Api {
                status,
                message: error,
                detail,
            }
        }
        Err(_) => unexpected(status, body),
    }
}

async fn json<T: DeserializeOwned>(request: RequestBuilder) -> Result<T> {
    let (status, _, body) = send(request).await?;
    serde_json::from_slice(&body).map_err(|_| unexpected(status, &body))
}

fn unexpected(status: u16, body: &[u8]) -> CaptureClientError {
    let text = String::from_utf8_lossy(body);
    let text = text.trim();
    let mut detail: String = text.chars().take(QUOTED_CHARACTERS).collect();
    if detail.len() < text.len() {
        detail.push_str("...");
    }
    if detail.is_empty() {
        detail = "an empty body".to_owned();
    }
    CaptureClientError::Unexpected { status, detail }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
