use actix_multipart::form::{MultipartForm, tempfile::TempFile};
use actix_web::{HttpResponse, Scope, get, http::StatusCode, post, web};
use log::error;
use serde_json::json;
use webapi_model::{
    AnimationTranslationsQuery, RemoveAnimationRequest, SwitchAnimationRequest,
    SwitchAnimationResponse,
};

use crate::{
    AnimationController, animations, parameters,
    program::Program,
    requests::{detached, error_response},
};

#[post("/reload/")]
async fn reload(
    animations: web::Data<animations::Logic>,
    controller: web::Data<AnimationController>,
    parameters: web::Data<parameters::Logic>,
    program: web::Data<Program>,
) -> HttpResponse {
    let change = async move {
        let mut controller = controller.lock().await;
        if let Some((entry, playlist)) = program.entry().zip(program.playlist_state()) {
            return animations.reload_entry(entry, playlist, &controller).await;
        }
        animations.reload(&mut controller, &parameters).await
    };
    let result = match detached(change).await {
        Ok(result) => result,
        Err(reason) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, reason),
    };
    match result {
        Ok(animation) => HttpResponse::Ok().json(SwitchAnimationResponse { animation }),
        Err(animations::LogicError::InternalError(e)) => {
            HttpResponse::InternalServerError().json(json!({ "error": e }))
        }
        Err(animations::LogicError::InvalidAnimation(e)) => {
            HttpResponse::NotAcceptable().json(json!({ "error": e.to_string() }))
        }
        Err(animations::LogicError::NoSuchAnimation(animation_id)) => HttpResponse::NotAcceptable()
            .json(json!({ "error": format!("no such animation: {animation_id}, it might have been removed")} )),
        Err(e @ animations::LogicError::NoAnimationSelected) => {
            HttpResponse::BadRequest().json(json!({ "error": e.to_string() }))
        }
        Err(e @ animations::LogicError::LightsReserved) => {
            HttpResponse::Conflict().json(json!({ "error": e.to_string() }))
        }
    }
}

#[post("/switch/")]
async fn switch(
    mut form: web::Json<SwitchAnimationRequest>,
    animations: web::Data<animations::Logic>,
    controller: web::Data<AnimationController>,
    parameters: web::Data<parameters::Logic>,
    program: web::Data<Program>,
) -> HttpResponse {
    let change = async move {
        let mut controller = controller.lock().await;
        let initial_parameters = form.params.take();
        let animation = animations
            .switch(
                &form.animation_id,
                initial_parameters,
                &mut controller,
                &parameters,
            )
            .await?;
        program.changed_by_hand(&controller, Some(form.animation_id.clone()));
        Ok(animation)
    };
    let result = match detached(change).await {
        Ok(result) => result,
        Err(reason) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, reason),
    };
    match result {
        Ok(animation) => HttpResponse::Ok().json(SwitchAnimationResponse { animation }),
        Err(animations::LogicError::InternalError(e)) => {
            HttpResponse::InternalServerError().json(json!({ "error": e }))
        }
        Err(animations::LogicError::InvalidAnimation(e)) => {
            HttpResponse::NotAcceptable().json(json!({ "error": e.to_string() }))
        }
        Err(animations::LogicError::NoSuchAnimation(animation_id)) => HttpResponse::NotFound()
            .json(json!({ "error": format!("no such animation: {animation_id}") })),
        Err(e @ animations::LogicError::NoAnimationSelected) => {
            error!("Unexpected logic error in /switch/ call: {e}");
            HttpResponse::InternalServerError().json(json!({"error": "unexpected failure"}))
        }
        Err(e @ animations::LogicError::LightsReserved) => {
            HttpResponse::Conflict().json(json!({ "error": e.to_string() }))
        }
    }
}

#[post("/turn_off/")]
async fn turn_off(
    animations: web::Data<animations::Logic>,
    controller: web::Data<AnimationController>,
    program: web::Data<Program>,
) -> HttpResponse {
    let change = async move {
        let controller = controller.lock().await;
        animations.turn_off(&controller).await?;
        program.changed_by_hand(&controller, None);
        Ok(())
    };
    let result = match detached(change).await {
        Ok(result) => result,
        Err(reason) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, reason),
    };
    match result {
        Ok(()) => HttpResponse::Ok().json(()),
        Err(e @ animations::LogicError::LightsReserved) => {
            HttpResponse::Conflict().json(json!({ "error": e.to_string() }))
        }
        Err(e) => HttpResponse::InternalServerError().json(json!({ "error": e.to_string() })),
    }
}

#[post("/discover/")]
async fn discover(
    animations: web::Data<animations::Logic>,
    controller: web::Data<AnimationController>,
) -> HttpResponse {
    let change = async move {
        let controller = controller.lock().await;
        animations.discover(&controller).await
    };
    let result = match detached(change).await {
        Ok(result) => result,
        Err(reason) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, reason),
    };
    match result {
        Ok(animations) => HttpResponse::Ok().json(animations),
        Err(animations::LogicError::InternalError(e)) => {
            HttpResponse::InternalServerError().json(json!({"error": e}))
        }
        Err(e) => {
            error!("Unexpected logic error in /discover/ call: {e}");
            HttpResponse::InternalServerError().json(json!({"error": "unexpected failure"}))
        }
    }
}

#[get("/list/")]
async fn list(
    animations: web::Data<animations::Logic>,
    controller: web::Data<AnimationController>,
) -> HttpResponse {
    let controller = controller.lock().await;
    match animations.list(&controller).await {
        Ok(animations) => HttpResponse::Ok().json(animations),
        Err(animations::LogicError::InternalError(e)) => {
            HttpResponse::InternalServerError().json(json!({"error": e}))
        }
        Err(e) => {
            error!("Unexpected logic error in /list/ call: {e}");
            HttpResponse::InternalServerError().json(json!({"error": "unexpected failure"}))
        }
    }
}

#[get("/translations/")]
async fn translations(
    query: web::Query<AnimationTranslationsQuery>,
    animations: web::Data<animations::Logic>,
) -> HttpResponse {
    match animations.translations(&query.language).await {
        Ok(translations) => HttpResponse::Ok().json(translations),
        Err(e) => HttpResponse::InternalServerError().json(json!({ "error": e.to_string() })),
    }
}

#[derive(Debug, MultipartForm)]
struct AnimationInstallForm {
    #[multipart(limit = "10MB")]
    file: TempFile,
}

#[post("/install/")]
async fn install(
    form: MultipartForm<AnimationInstallForm>,
    animations: web::Data<animations::Logic>,
    controller: web::Data<AnimationController>,
) -> HttpResponse {
    let change = async move {
        let controller = controller.lock().await;
        animations
            .install(&controller, form.0.file.file.path())
            .await
    };
    let result = match detached(change).await {
        Ok(result) => result,
        Err(reason) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, reason),
    };
    match result {
        Ok(animations) => HttpResponse::Ok().json(animations),
        Err(animations::LogicError::InvalidAnimation(e)) => {
            HttpResponse::BadRequest().json(json!({"error": e.to_string()}))
        }
        Err(animations::LogicError::InternalError(e)) => {
            HttpResponse::InternalServerError().json(json!({"error": e}))
        }
        Err(e) => {
            error!("Unexpected logic error in /list/ call: {e}");
            HttpResponse::InternalServerError().json(json!({"error": "unexpected failure"}))
        }
    }
}

#[post("/remove/")]
async fn remove(
    form: web::Json<RemoveAnimationRequest>,
    animations: web::Data<animations::Logic>,
    controller: web::Data<AnimationController>,
) -> HttpResponse {
    let change = async move {
        let controller = controller.lock().await;
        animations.remove(&controller, &form.0.animation_id).await
    };
    let result = match detached(change).await {
        Ok(result) => result,
        Err(reason) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, reason),
    };
    match result {
        Ok(animations) => HttpResponse::Ok().json(animations),
        Err(animations::LogicError::InternalError(e)) => {
            HttpResponse::InternalServerError().json(json!({"error": e}))
        }
        Err(e) => {
            error!("Unexpected logic error in /list/ call: {e}");
            HttpResponse::InternalServerError().json(json!({"error": "unexpected failure"}))
        }
    }
}

pub fn service() -> Scope {
    web::scope("/animations")
        .service(reload)
        .service(switch)
        .service(turn_off)
        .service(discover)
        .service(list)
        .service(translations)
        .service(install)
        .service(remove)
}
