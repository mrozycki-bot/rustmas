use std::collections::HashMap;

use actix_web::{HttpResponse, Scope, get, http::StatusCode, post, web};
use serde_json::json;
use webapi_model::{
    GetEventGeneratorSchemaResponse, SendEventRequest, SetEventGeneratorParametersRequest,
    state::ChangeResponse,
};

use crate::{
    AnimationController,
    requests::{detached, error_response},
    state::SharedState,
};

#[post("/restart/")]
async fn restart(controller: web::Data<AnimationController>) -> HttpResponse {
    controller.lock().await.restart_event_generators().await;
    HttpResponse::Ok().json(())
}

#[get("/schema/")]
async fn get_schema(controller: web::Data<AnimationController>) -> HttpResponse {
    HttpResponse::Ok().json(GetEventGeneratorSchemaResponse {
        event_generators: controller
            .lock()
            .await
            .get_event_generator_parameters()
            .await,
    })
}

/// Changes the parameters given; the others keep their values, as they may have been changed by
/// another client. Generators whose values stay the same are left alone, as a change restarts them.
#[post("/values/")]
async fn set_parameters(
    params: web::Json<SetEventGeneratorParametersRequest>,
    controller: web::Data<AnimationController>,
    state: web::Data<SharedState>,
) -> HttpResponse {
    let mut changes = params.into_inner().event_generators;
    let change = async move {
        let controller = controller.lock().await;
        let mut values = HashMap::new();
        for generator in controller.get_event_generator_parameters().await {
            let Some(changes) = changes.remove(&generator.id) else {
                continue;
            };
            let mut merged = generator.values.clone();
            merged.extend(changes);
            if merged != generator.values {
                values.insert(generator.id, merged);
            }
        }
        for id in changes.keys() {
            log::warn!("No such event generator: {id}");
        }
        let result = controller.set_event_generator_parameters(&values).await;
        // Published even after an error, as some of them may have changed.
        let revision = state.event_generators_changed(&controller).await;
        result.map(|()| revision)
    };
    match detached(change).await {
        Ok(Ok(revision)) => HttpResponse::Ok().json(ChangeResponse { revision }),
        Ok(Err(e)) => error_response(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(reason) => error_response(StatusCode::INTERNAL_SERVER_ERROR, reason),
    }
}

#[post("/send/")]
async fn send(
    params: web::Json<SendEventRequest>,
    controller: web::Data<AnimationController>,
) -> HttpResponse {
    match controller
        .lock()
        .await
        .send_event(params.into_inner().event)
        .await
    {
        Ok(_) => HttpResponse::Ok().json(()),
        Err(e) => HttpResponse::InternalServerError().json(json!({ "error": e.to_string() })),
    }
}

pub fn service() -> Scope {
    web::scope("/events")
        .service(restart)
        .service(get_schema)
        .service(set_parameters)
        .service(send)
}
