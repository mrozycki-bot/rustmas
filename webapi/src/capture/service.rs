//! The HTTP side of capturing, see `webapi/CAPTURE_API.md`.

use std::future::Future;

use actix_web::{HttpRequest, HttpResponse, Scope, get, http::StatusCode, http::header, post, web};
use log::error;
use rustmas_light_detection::{DEBUG_STAGE_NAMES, PictureFormat, write_coordinates};
use serde::{Deserialize, Serialize};
use webapi_model::capture::{
    CaptureDetailsRequest, CaptureLightsRequest, CaptureOffset, CapturePicture,
    CaptureRecalculateRequest, CaptureTrunkRequest, CaptureView, CreateCaptureSessionRequest,
    MAX_CAPTURE_PICTURE_BYTES,
};

use super::{
    CaptureError, Logic, RequestedPicture,
    storage::{Picture, SessionId},
};
use crate::requests;

type Capture = web::Data<Logic>;

/// The body of a picture upload, or why it couldn't be read.
type Body = Result<web::Bytes, actix_web::Error>;

/// The query of uploads, skips and retakes.
#[derive(Deserialize)]
struct AttemptQuery {
    /// The attempt the client is capturing.
    attempt: Option<u32>,
}

/// The query, or why it couldn't be read.
type Query = Result<web::Query<AttemptQuery>, actix_web::Error>;

/// The attempt a request names, if any.
type Attempt = Result<Option<u32>, CaptureError>;

fn named_attempt(query: Query) -> Attempt {
    query
        .map(|query| query.attempt)
        .map_err(|e| CaptureError::InvalidInput(format!("invalid query: {e}")))
}

fn session_id(id: &str) -> Result<SessionId, CaptureError> {
    // No session can have an invalid ID.
    SessionId::parse(id).ok_or_else(|| CaptureError::NotFound("no such session".into()))
}

fn view_name(name: &str) -> Result<CaptureView, CaptureError> {
    CaptureView::from_name(name).ok_or_else(|| {
        CaptureError::InvalidInput(format!(
            "unknown view {name:?}, the views are front, right, back and left"
        ))
    })
}

fn view_path(id: &str, view: &str) -> Result<(SessionId, CaptureView), CaptureError> {
    Ok((session_id(id)?, view_name(view)?))
}

fn light_path(
    id: &str,
    view: &str,
    index: &str,
) -> Result<(SessionId, CaptureView, usize), CaptureError> {
    let (id, view) = view_path(id, view)?;
    let index = index
        .parse()
        .map_err(|_| CaptureError::InvalidInput(format!("invalid light index {index:?}")))?;
    Ok((id, view, index))
}

/// The uploaded picture, if all of it has arrived.
fn picture_body(request: &HttpRequest, body: Body) -> Result<web::Bytes, CaptureError> {
    let body = body.map_err(|e| {
        if e.as_response_error().status_code() == StatusCode::PAYLOAD_TOO_LARGE {
            CaptureError::TooLarge
        } else {
            CaptureError::InvalidInput(format!("cannot read the body: {e}"))
        }
    })?;
    // The server takes the end of a connection for the end of a body, even if more was announced.
    // The announced length is that of the body as sent, so it says nothing about a compressed one.
    let header = |name| request.headers().get(name)?.to_str().ok();
    let announced = header(header::CONTENT_LENGTH)
        .filter(|_| header(header::CONTENT_ENCODING).is_none())
        .and_then(|length| length.parse::<usize>().ok());
    match announced {
        Some(length) if length != body.len() => Err(CaptureError::InvalidInput(format!(
            "the body is incomplete: {} of {length} bytes have arrived",
            body.len()
        ))),
        _ => Ok(body),
    }
}

fn error_response(error: &CaptureError) -> HttpResponse {
    if error.status() == StatusCode::INTERNAL_SERVER_ERROR {
        error!("{error}");
    }
    if let Some(detail) = error.detail() {
        return requests::structured_error_response(error.status(), error, &detail);
    }
    requests::error_response(error.status(), error)
}

fn json<T: Serialize>(result: Result<T, CaptureError>) -> HttpResponse {
    match result {
        Ok(body) => HttpResponse::Ok().json(body),
        Err(error) => error_response(&error),
    }
}

/// `fixed` tells that this address will never give another picture.
fn picture(result: Result<(Vec<u8>, PictureFormat), CaptureError>, fixed: bool) -> HttpResponse {
    match result {
        Ok((bytes, format)) => {
            let mut response = HttpResponse::Ok();
            response.content_type(format.mime_type());
            if fixed {
                response.insert_header((header::CACHE_CONTROL, "private, max-age=86400"));
            }
            response.body(bytes)
        }
        Err(error) => error_response(&error),
    }
}

fn csv(result: Result<Vec<u8>, CaptureError>) -> HttpResponse {
    match result {
        Ok(bytes) => HttpResponse::Ok()
            .content_type("text/csv; charset=utf-8")
            .body(bytes),
        Err(error) => error_response(&error),
    }
}

/// Carries out a change completely, even if the client goes away, and answers with its result.
async fn change<T: Serialize + Send + 'static>(
    change: impl Future<Output = Result<T, CaptureError>> + Send + 'static,
) -> HttpResponse {
    json(
        requests::detached(change)
            .await
            .map_err(CaptureError::Internal)
            .and_then(|result| result),
    )
}

#[get("/sessions/")]
async fn list(capture: Capture) -> HttpResponse {
    json(capture.list().await)
}

#[post("/sessions/")]
async fn create(request: web::Json<CreateCaptureSessionRequest>, capture: Capture) -> HttpResponse {
    let request = request.into_inner();
    change(async move { capture.create(request).await }).await
}

#[get("/sessions/{id}/")]
async fn status(path: web::Path<String>, capture: Capture) -> HttpResponse {
    json(async { capture.status(&session_id(&path)?).await }.await)
}

#[post("/sessions/{id}/activate/")]
async fn activate(path: web::Path<String>, capture: Capture) -> HttpResponse {
    change(async move { capture.activate(&session_id(&path)?).await }).await
}

#[post("/sessions/{id}/release/")]
async fn release(path: web::Path<String>, capture: Capture) -> HttpResponse {
    change(async move { capture.release(&session_id(&path)?).await }).await
}

#[post("/sessions/{id}/delete/")]
async fn delete(path: web::Path<String>, capture: Capture) -> HttpResponse {
    change(async move { capture.delete(&session_id(&path)?).await }).await
}

#[post("/sessions/{id}/details/")]
async fn set_details(
    path: web::Path<String>,
    request: web::Json<CaptureDetailsRequest>,
    capture: Capture,
) -> HttpResponse {
    let request = request.into_inner();
    change(async move { capture.set_details(&session_id(&path)?, request).await }).await
}

#[post("/sessions/{id}/offset/")]
async fn set_offset(
    path: web::Path<String>,
    request: web::Json<CaptureOffset>,
    capture: Capture,
) -> HttpResponse {
    let request = request.into_inner();
    change(async move { capture.set_offset(&session_id(&path)?, request).await }).await
}

#[post("/sessions/{id}/archive/")]
async fn archive(path: web::Path<String>, capture: Capture) -> HttpResponse {
    change(async move { capture.set_archived(&session_id(&path)?, true).await }).await
}

#[post("/sessions/{id}/unarchive/")]
async fn unarchive(path: web::Path<String>, capture: Capture) -> HttpResponse {
    change(async move { capture.set_archived(&session_id(&path)?, false).await }).await
}

#[post("/sessions/{id}/views/{view}/aim/")]
async fn aim(path: web::Path<(String, String)>, capture: Capture) -> HttpResponse {
    change(async move {
        let (id, view) = view_path(&path.0, &path.1)?;
        capture.aim(&id, view).await
    })
    .await
}

#[post("/sessions/{id}/views/{view}/start/")]
async fn start(path: web::Path<(String, String)>, capture: Capture) -> HttpResponse {
    change(async move {
        let (id, view) = view_path(&path.0, &path.1)?;
        capture.start(&id, view).await
    })
    .await
}

#[post("/sessions/{id}/views/{view}/sync/")]
async fn sync(path: web::Path<(String, String)>, capture: Capture) -> HttpResponse {
    change(async move {
        let (id, view) = view_path(&path.0, &path.1)?;
        capture.sync(&id, view).await
    })
    .await
}

/// Header sent by clients that want `200 OK` headers flushed as soon as the lights for the next
/// step have been switched, while the uploaded picture is still being processed.
const EARLY_LIGHTS_HEADER: &str = "x-early-lights";
const LIGHTS_READY_HEADER: &str = "x-lights-ready";

fn wants_early_lights(request: &HttpRequest) -> bool {
    request
        .headers()
        .get(EARLY_LIGHTS_HEADER)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

async fn upload_light(
    path: web::Path<(String, String, String)>,
    kind: CapturePicture,
    attempt: Attempt,
    bytes: Result<web::Bytes, CaptureError>,
    early_lights: bool,
    capture: Capture,
) -> HttpResponse {
    if !early_lights {
        return change(async move {
            let (id, view, index) = light_path(&path.0, &path.1, &path.2)?;
            let attempt = attempt?;
            capture
                .upload_light(&id, view, index, kind, attempt, bytes?)
                .await
        })
        .await;
    }
    let started = requests::detached(async move {
        let (id, view, index) = light_path(&path.0, &path.1, &path.2)?;
        let attempt = attempt?;
        capture
            .start_upload_light(&id, view, index, kind, attempt, bytes?)
            .await
    })
    .await
    .map_err(CaptureError::Internal)
    .and_then(|result| result);

    match started {
        Err(error) => error_response(&error),
        Ok(started) => HttpResponse::Ok()
            .content_type("application/json")
            .insert_header((
                LIGHTS_READY_HEADER,
                if started.lights_ready {
                    "true"
                } else {
                    "false"
                },
            ))
            .insert_header(("X-Accel-Buffering", "no"))
            .streaming(async_stream::stream! {
                // Flush headers immediately through Actix-web and any reverse proxy.
                yield Ok::<web::Bytes, actix_web::Error>(web::Bytes::from_static(b" "));
                let body = match started.finish.await {
                    Ok(Ok(response)) => serde_json::to_vec(&response).unwrap_or_else(|e| {
                        serde_json::json!({ "error": e.to_string(), "status": 500 })
                            .to_string()
                            .into_bytes()
                    }),
                    Ok(Err(error)) => {
                        if error.status() == StatusCode::INTERNAL_SERVER_ERROR {
                            error!("{error}");
                        }
                        serde_json::json!({
                            "error": error.to_string(),
                            "status": error.status().as_u16(),
                        })
                        .to_string()
                        .into_bytes()
                    }
                    Err(_) => serde_json::json!({
                        "error": "the request failed unexpectedly, see the log of the backend",
                        "status": 500,
                    })
                    .to_string()
                    .into_bytes(),
                };
                yield Ok(web::Bytes::from(body));
            }),
    }
}

#[post("/sessions/{id}/views/{view}/lights/{index}/off/")]
async fn upload_off(
    path: web::Path<(String, String, String)>,
    query: Query,
    request: HttpRequest,
    body: Body,
    capture: Capture,
) -> HttpResponse {
    let early_lights = wants_early_lights(&request);
    let bytes = picture_body(&request, body);
    upload_light(
        path,
        CapturePicture::Off,
        named_attempt(query),
        bytes,
        early_lights,
        capture,
    )
    .await
}

#[post("/sessions/{id}/views/{view}/lights/{index}/on/")]
async fn upload_on(
    path: web::Path<(String, String, String)>,
    query: Query,
    request: HttpRequest,
    body: Body,
    capture: Capture,
) -> HttpResponse {
    let early_lights = wants_early_lights(&request);
    let bytes = picture_body(&request, body);
    upload_light(
        path,
        CapturePicture::On,
        named_attempt(query),
        bytes,
        early_lights,
        capture,
    )
    .await
}

#[post("/sessions/{id}/views/{view}/lights/{index}/skip/")]
async fn skip(
    path: web::Path<(String, String, String)>,
    query: Query,
    capture: Capture,
) -> HttpResponse {
    let attempt = named_attempt(query);
    change(async move {
        let (id, view, index) = light_path(&path.0, &path.1, &path.2)?;
        capture.skip(&id, view, index, attempt?).await
    })
    .await
}

#[post("/sessions/{id}/views/{view}/lights/{index}/retake/")]
async fn retake(
    path: web::Path<(String, String, String)>,
    query: Query,
    capture: Capture,
) -> HttpResponse {
    let attempt = named_attempt(query);
    change(async move {
        let (id, view, index) = light_path(&path.0, &path.1, &path.2)?;
        capture.retake(&id, view, index, attempt?).await
    })
    .await
}

#[post("/sessions/{id}/views/{view}/reference/")]
async fn upload_reference(
    path: web::Path<(String, String)>,
    query: Query,
    request: HttpRequest,
    body: Body,
    capture: Capture,
) -> HttpResponse {
    let bytes = picture_body(&request, body);
    let attempt = named_attempt(query);
    change(async move {
        let (id, view) = view_path(&path.0, &path.1)?;
        capture.upload_reference(&id, view, attempt?, bytes?).await
    })
    .await
}

async fn view_picture(
    path: Result<(SessionId, CaptureView), CaptureError>,
    query: Query,
    kind: RequestedPicture,
    capture: Capture,
) -> HttpResponse {
    let attempt = named_attempt(query);
    // Debug images are written again by a recalculation.
    let fixed = matches!(
        kind,
        RequestedPicture::Saved(Picture::Off(_) | Picture::On(_) | Picture::ReferenceRaw)
    ) && matches!(attempt, Ok(Some(_)));
    let result = async {
        let (id, view) = path?;
        capture.picture(&id, view, kind, attempt?).await
    };
    picture(result.await, fixed)
}

async fn light_picture(
    path: &(String, String, String),
    query: Query,
    kind: impl FnOnce(usize) -> RequestedPicture,
    capture: Capture,
) -> HttpResponse {
    match light_path(&path.0, &path.1, &path.2) {
        Ok((id, view, index)) => view_picture(Ok((id, view)), query, kind(index), capture).await,
        Err(error) => error_response(&error),
    }
}

#[get("/sessions/{id}/views/{view}/lights/{index}/off/")]
async fn off_picture(
    path: web::Path<(String, String, String)>,
    query: Query,
    capture: Capture,
) -> HttpResponse {
    light_picture(
        &path,
        query,
        |i| RequestedPicture::Saved(Picture::Off(i)),
        capture,
    )
    .await
}

#[get("/sessions/{id}/views/{view}/lights/{index}/on/")]
async fn on_picture(
    path: web::Path<(String, String, String)>,
    query: Query,
    capture: Capture,
) -> HttpResponse {
    light_picture(
        &path,
        query,
        |i| RequestedPicture::Saved(Picture::On(i)),
        capture,
    )
    .await
}

#[get("/sessions/{id}/views/{view}/lights/{index}/marked/")]
async fn marked_picture(
    path: web::Path<(String, String, String)>,
    query: Query,
    capture: Capture,
) -> HttpResponse {
    light_picture(&path, query, RequestedPicture::Marked, capture).await
}

#[get("/sessions/{id}/views/{view}/lights/{index}/debug/{stage}/")]
async fn debug_picture(
    path: web::Path<(String, String, String, String)>,
    query: Query,
    capture: Capture,
) -> HttpResponse {
    let (id, view, index, stage) = path.into_inner();
    let Some(stage) = DEBUG_STAGE_NAMES.into_iter().find(|&name| name == stage) else {
        return error_response(&CaptureError::NotFound("no such picture".into()));
    };
    light_picture(
        &(id, view, index),
        query,
        |index| RequestedPicture::Saved(Picture::Stage(index, stage)),
        capture,
    )
    .await
}

#[get("/sessions/{id}/views/{view}/reference/")]
async fn reference_picture(
    path: web::Path<(String, String)>,
    query: Query,
    capture: Capture,
) -> HttpResponse {
    let path = view_path(&path.0, &path.1);
    view_picture(path, query, RequestedPicture::Reference, capture).await
}

#[get("/sessions/{id}/views/{view}/reference/raw/")]
async fn raw_reference_picture(
    path: web::Path<(String, String)>,
    query: Query,
    capture: Capture,
) -> HttpResponse {
    let path = view_path(&path.0, &path.1);
    let kind = RequestedPicture::Saved(Picture::ReferenceRaw);
    view_picture(path, query, kind, capture).await
}

#[post("/sessions/{id}/pictures/delete/")]
async fn delete_pictures(path: web::Path<String>, capture: Capture) -> HttpResponse {
    change(async move { capture.delete_pictures(&session_id(&path)?).await }).await
}

#[get("/sessions/{id}/views/{view}/csv/")]
async fn view_csv(path: web::Path<(String, String)>, capture: Capture) -> HttpResponse {
    csv(async {
        let (id, view) = view_path(&path.0, &path.1)?;
        capture.view_csv(&id, view).await
    }
    .await)
}

#[get("/sessions/{id}/views/{view}/detections/")]
async fn detections(path: web::Path<(String, String)>, capture: Capture) -> HttpResponse {
    json(
        async {
            let (id, view) = view_path(&path.0, &path.1)?;
            capture.detections(&id, view).await
        }
        .await,
    )
}

async fn set_rejected(
    path: web::Path<(String, String)>,
    request: web::Json<CaptureLightsRequest>,
    reject: bool,
    capture: Capture,
) -> HttpResponse {
    let request = request.into_inner();
    change(async move {
        let (id, view) = view_path(&path.0, &path.1)?;
        capture.set_rejected(&id, view, request, reject).await
    })
    .await
}

#[post("/sessions/{id}/views/{view}/reject/")]
async fn reject_detections(
    path: web::Path<(String, String)>,
    request: web::Json<CaptureLightsRequest>,
    capture: Capture,
) -> HttpResponse {
    set_rejected(path, request, true, capture).await
}

#[post("/sessions/{id}/views/{view}/restore/")]
async fn restore_detections(
    path: web::Path<(String, String)>,
    request: web::Json<CaptureLightsRequest>,
    capture: Capture,
) -> HttpResponse {
    set_rejected(path, request, false, capture).await
}

#[post("/sessions/{id}/views/{view}/trunk/")]
async fn mark_trunk(
    path: web::Path<(String, String)>,
    request: web::Json<CaptureTrunkRequest>,
    capture: Capture,
) -> HttpResponse {
    let request = request.into_inner();
    change(async move {
        let (id, view) = view_path(&path.0, &path.1)?;
        capture.set_trunk(&id, view, request).await
    })
    .await
}

#[get("/sessions/{id}/result/")]
async fn get_result(path: web::Path<String>, capture: Capture) -> HttpResponse {
    change(async move { capture.result(&session_id(&path)?).await }).await
}

#[get("/sessions/{id}/result/csv/")]
async fn get_result_csv(path: web::Path<String>, capture: Capture) -> HttpResponse {
    let result = requests::detached(async move {
        let result = capture.result(&session_id(&path)?).await?;
        let mut csv = Vec::new();
        write_coordinates(&mut csv, &result.points)
            .map_err(|e| CaptureError::Internal(e.to_string()))?;
        Ok(csv)
    })
    .await;
    csv(result
        .map_err(CaptureError::Internal)
        .and_then(|result| result))
}

#[post("/sessions/{id}/recalculate/")]
async fn recalculate(
    path: web::Path<String>,
    request: web::Json<CaptureRecalculateRequest>,
    capture: Capture,
) -> HttpResponse {
    let request = request.into_inner();
    change(async move { capture.recalculate(&session_id(&path)?, request).await }).await
}

#[post("/sessions/{id}/recalculate/cancel/")]
async fn cancel_recalculation(path: web::Path<String>, capture: Capture) -> HttpResponse {
    change(async move { capture.cancel_recalculation(&session_id(&path)?).await }).await
}

#[post("/sessions/{id}/apply/")]
async fn apply(path: web::Path<String>, capture: Capture) -> HttpResponse {
    change(async move { capture.apply(&session_id(&path)?).await }).await
}

async fn no_such_endpoint() -> HttpResponse {
    requests::error_response(StatusCode::NOT_FOUND, "no such endpoint")
}

pub fn service() -> Scope {
    web::scope("/capture")
        .app_data(web::PayloadConfig::new(MAX_CAPTURE_PICTURE_BYTES))
        .app_data(requests::json_config())
        .service(list)
        .service(create)
        .service(status)
        .service(activate)
        .service(release)
        .service(delete)
        .service(set_details)
        .service(set_offset)
        .service(archive)
        .service(unarchive)
        .service(delete_pictures)
        .service(aim)
        .service(start)
        .service(sync)
        .service(upload_off)
        .service(upload_on)
        .service(off_picture)
        .service(on_picture)
        .service(marked_picture)
        .service(debug_picture)
        .service(skip)
        .service(retake)
        .service(upload_reference)
        .service(reference_picture)
        .service(raw_reference_picture)
        .service(view_csv)
        .service(detections)
        .service(reject_detections)
        .service(restore_detections)
        .service(mark_trunk)
        .service(get_result)
        .service(get_result_csv)
        .service(recalculate)
        .service(cancel_recalculation)
        .service(apply)
        .default_service(web::to(no_such_endpoint))
}
