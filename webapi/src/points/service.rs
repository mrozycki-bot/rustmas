use actix_web::{HttpResponse, Scope, http::StatusCode, post, web};
use webapi_model::capture::CenterPointsRequest;

use super::{PointsStore, ReplaceError, StoreError, center_active_points};
use crate::{AnimationController, animations, requests};

/// The status and body for an error from replacing the points.
pub fn replace_error_response(error: &ReplaceError) -> HttpResponse {
    let status = match error {
        ReplaceError::LightsReserved => StatusCode::CONFLICT,
        ReplaceError::Store(StoreError::Invalid(_)) => StatusCode::BAD_REQUEST,
        ReplaceError::Store(_) | ReplaceError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    if status == StatusCode::INTERNAL_SERVER_ERROR {
        log::error!("{error}");
    }
    requests::error_response(status, error)
}

#[post("/center/")]
async fn center(
    offset: web::Json<CenterPointsRequest>,
    controller: web::Data<AnimationController>,
    points: web::Data<PointsStore>,
    animations: web::Data<animations::Logic>,
) -> HttpResponse {
    let offset = offset.into_inner();
    let change =
        async move { center_active_points(&controller, &points, &animations, offset).await };
    match requests::detached(change).await {
        Ok(Ok(replaced)) => HttpResponse::Ok().json(replaced),
        Ok(Err(error)) => replace_error_response(&error),
        Err(e) => requests::error_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub fn service() -> Scope {
    web::scope("/points")
        .app_data(requests::json_config())
        .service(center)
}
