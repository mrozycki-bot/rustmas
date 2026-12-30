use actix_web::{HttpResponse, Scope, get, http::StatusCode, post, put, web};
use rustmas_animator::Controller;
use serde::Serialize;
use serde_json::json;
use webapi_model::schedule::{
    FollowScheduleRequest, PreviewScheduleRequest, ReplaceScheduleRequest,
};

use super::{
    Logic,
    logic::{Available, ScheduleError},
};
use crate::{
    AnimationController, animations, playlists,
    program::Program,
    requests::{detached, error_response, json_config, structured_error_response},
    state::SharedState,
};

/// The answer to a request which ran detached.
fn respond<T: Serialize>(result: Result<Result<T, ScheduleError>, String>) -> HttpResponse {
    let error = match result {
        Ok(Ok(answer)) => return HttpResponse::Ok().json(answer),
        Ok(Err(error)) => error,
        Err(reason) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, reason),
    };
    let status = match &error {
        ScheduleError::Stale => StatusCode::PRECONDITION_FAILED,
        ScheduleError::Invalid(problems) => {
            let detail = json!({ "problems": problems });
            return structured_error_response(StatusCode::BAD_REQUEST, &error, &detail);
        }
        ScheduleError::TooManyRules | ScheduleError::TooManyDays => StatusCode::BAD_REQUEST,
        ScheduleError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    error_response(status, error)
}

async fn available(
    controller: &Controller,
    playlists: &playlists::Logic,
    animations: &animations::Logic,
) -> Result<Available, ScheduleError> {
    let internal = |e: &dyn std::error::Error| ScheduleError::Internal(e.to_string());
    let playlists = playlists.list().await.map_err(|e| internal(&e))?;
    let animations = animations
        .list(controller)
        .await
        .map_err(|e| internal(&e))?;
    Ok(Available {
        playlists: playlists.into_iter().map(|p| p.id).collect(),
        animations: animations.animations.into_iter().map(|a| a.id).collect(),
    })
}

#[get("/")]
async fn read(schedule: web::Data<Logic>) -> HttpResponse {
    HttpResponse::Ok().json(schedule.get())
}

#[put("/")]
async fn replace(
    request: web::Json<ReplaceScheduleRequest>,
    schedule: web::Data<Logic>,
    playlists: web::Data<playlists::Logic>,
    animations: web::Data<animations::Logic>,
    controller: web::Data<AnimationController>,
    program: web::Data<Program>,
    state: web::Data<SharedState>,
) -> HttpResponse {
    let replace = async move {
        // No playlist can be deleted meanwhile.
        let controller = controller.lock().await;
        let available = available(&controller, &playlists, &animations).await?;
        schedule.replace(request.into_inner(), &available).await?;
        state.schedule_changed();
        program.schedule_changed(&controller).await;
        Ok(schedule.get())
    };
    respond(detached(replace).await)
}

#[post("/follow/")]
async fn follow(
    request: web::Json<FollowScheduleRequest>,
    schedule: web::Data<Logic>,
    controller: web::Data<AnimationController>,
    program: web::Data<Program>,
    state: web::Data<SharedState>,
) -> HttpResponse {
    let follow = async move {
        let controller = controller.lock().await;
        schedule.set_followed(request.followed).await?;
        state.schedule_changed();
        program.schedule_changed(&controller).await;
        Ok(())
    };
    respond(detached(follow).await)
}

/// Ends what was changed by hand.
#[post("/return/")]
async fn go_back(
    controller: web::Data<AnimationController>,
    program: web::Data<Program>,
) -> HttpResponse {
    let go_back = async move {
        program.return_to_schedule(&*controller.lock().await);
        Ok(())
    };
    respond(detached(go_back).await)
}

#[post("/preview/")]
async fn preview(
    request: web::Json<PreviewScheduleRequest>,
    schedule: web::Data<Logic>,
    playlists: web::Data<playlists::Logic>,
    animations: web::Data<animations::Logic>,
    controller: web::Data<AnimationController>,
) -> HttpResponse {
    let preview = async move {
        let available = {
            let controller = controller.lock().await;
            available(&controller, &playlists, &animations).await?
        };
        schedule.preview(request.into_inner(), &available)
    };
    respond(detached(preview).await)
}

pub fn service() -> Scope {
    web::scope("/schedule")
        .app_data(json_config())
        .service(read)
        .service(replace)
        .service(follow)
        .service(go_back)
        .service(preview)
}
