use actix_web::{HttpResponse, Scope, get, http::StatusCode, post, web};
use webapi_model::{
    GetParametersResponse, PlayingAnimationRequest, SetAnimationParametersRequest,
    state::ChangeResponse,
};

use crate::{
    AnimationController,
    parameters::{self, LogicError},
    program::Program,
    requests::{detached, error_response},
};

fn logic_error_response(error: &LogicError) -> HttpResponse {
    let status = match error {
        LogicError::InternalError(_) => StatusCode::INTERNAL_SERVER_ERROR,
        LogicError::NoAnimationSelected
        | LogicError::OtherAnimation(_)
        | LogicError::OtherEntry
        | LogicError::AnimationStopped(_) => StatusCode::PRECONDITION_FAILED,
        LogicError::LightsReserved => StatusCode::CONFLICT,
    };
    // Without the prefix of `InternalError`.
    match error {
        LogicError::InternalError(reason) => error_response(status, reason),
        error => error_response(status, error),
    }
}

/// Fails if the request is for another entry of a playlist than the one playing. The controller has to
/// be locked.
fn ensure_entry(program: &Program, expected: Option<u64>) -> Result<(), LogicError> {
    if expected.is_none() || expected == program.entry().map(|entry| entry.id) {
        Ok(())
    } else {
        Err(LogicError::OtherEntry)
    }
}

/// The answer to a change that ran detached.
fn respond<T>(
    result: Result<Result<T, LogicError>, String>,
    success: impl FnOnce(T) -> HttpResponse,
) -> HttpResponse {
    match result {
        Ok(Ok(value)) => success(value),
        Ok(Err(error)) => logic_error_response(&error),
        Err(reason) => error_response(StatusCode::INTERNAL_SERVER_ERROR, reason),
    }
}

#[get("/")]
async fn get(controller: web::Data<AnimationController>) -> HttpResponse {
    // Detached, as a call of the animation which is given up halfway makes it unusable.
    let read = async move { controller.lock().await.get_parameters().await };
    match detached(read).await {
        Ok(Ok(animation)) => HttpResponse::Ok().json(GetParametersResponse {
            animation: Some(animation),
        }),
        Ok(Err(e)) => error_response(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(reason) => error_response(StatusCode::INTERNAL_SERVER_ERROR, reason),
    }
}

#[post("/")]
async fn post(
    params: web::Json<SetAnimationParametersRequest>,
    controller: web::Data<AnimationController>,
    parameters: web::Data<parameters::Logic>,
    program: web::Data<Program>,
) -> HttpResponse {
    let SetAnimationParametersRequest {
        animation_id,
        entry_id,
        values,
    } = params.into_inner();
    let change = async move {
        let mut controller = controller.lock().await;
        ensure_entry(&program, entry_id)?;
        parameters
            .set(&mut controller, animation_id.as_deref(), values)
            .await
    };
    respond(detached(change).await, |revision| {
        HttpResponse::Ok().json(ChangeResponse { revision })
    })
}

#[post("/save/")]
async fn save(
    request: Option<web::Json<PlayingAnimationRequest>>,
    controller: web::Data<AnimationController>,
    parameters: web::Data<parameters::Logic>,
    program: web::Data<Program>,
) -> HttpResponse {
    let change = async move {
        let controller = controller.lock().await;
        ensure_entry(&program, request.as_ref().and_then(|r| r.entry_id))?;
        let animation_id = request.as_ref().map(|r| r.animation_id.as_str());
        let in_playlist = program.entry().is_some();
        parameters
            .save(&controller, animation_id, in_playlist)
            .await
    };
    respond(detached(change).await, |()| HttpResponse::Ok().json(()))
}

#[post("/reset/")]
async fn reset(
    request: Option<web::Json<PlayingAnimationRequest>>,
    controller: web::Data<AnimationController>,
    parameters: web::Data<parameters::Logic>,
    program: web::Data<Program>,
) -> HttpResponse {
    let change = async move {
        let mut controller = controller.lock().await;
        ensure_entry(&program, request.as_ref().and_then(|r| r.entry_id))?;
        let animation_id = request.as_ref().map(|r| r.animation_id.as_str());
        let entry = program.entry().map(|entry| entry.values);
        parameters.reset(&mut controller, animation_id, entry).await
    };
    respond(detached(change).await, |animation| {
        HttpResponse::Ok().json(GetParametersResponse {
            animation: Some(animation),
        })
    })
}

pub fn service() -> Scope {
    web::scope("/params")
        .service(get)
        .service(save)
        .service(post)
        .service(reset)
}
