use actix_web::{HttpResponse, Scope, delete, get, http::StatusCode, post, put, web};
use serde::Serialize;
use webapi_model::playlists::{
    AppendEntryRequest, CreatePlaylistRequest, EntryValuesRequest, ListPlaylistsResponse,
    ReplacePlaylistRequest,
};

use super::{Logic, PlaylistError};
use crate::{
    animations::{self, LogicError as AnimationError},
    parameters,
    requests::{detached, error_response, json_config},
};

fn status(error: &PlaylistError) -> StatusCode {
    match error {
        PlaylistError::NoSuchPlaylist | PlaylistError::NoSuchEntry => StatusCode::NOT_FOUND,
        PlaylistError::Stale => StatusCode::PRECONDITION_FAILED,
        PlaylistError::TooManyEntries | PlaylistError::Invalid(_) => StatusCode::BAD_REQUEST,
        PlaylistError::Animation(AnimationError::NoSuchAnimation(_)) => StatusCode::NOT_FOUND,
        PlaylistError::Animation(AnimationError::InvalidAnimation(_)) => StatusCode::NOT_ACCEPTABLE,
        PlaylistError::Animation(_) | PlaylistError::Internal(_) => {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

/// The answer to a request which ran detached.
fn respond<T: Serialize>(result: Result<Result<T, PlaylistError>, String>) -> HttpResponse {
    match result {
        Ok(Ok(answer)) => HttpResponse::Ok().json(answer),
        Ok(Err(error)) => error_response(status(&error), error),
        Err(reason) => error_response(StatusCode::INTERNAL_SERVER_ERROR, reason),
    }
}

#[get("/")]
async fn list(playlists: web::Data<Logic>) -> HttpResponse {
    let read = async move {
        let playlists = playlists.list().await?;
        Ok(ListPlaylistsResponse { playlists })
    };
    respond(detached(read).await)
}

#[post("/")]
async fn create(
    request: web::Json<CreatePlaylistRequest>,
    playlists: web::Data<Logic>,
    animations: web::Data<animations::Logic>,
    parameters: web::Data<parameters::Logic>,
) -> HttpResponse {
    let change = async move {
        playlists
            .create(request.into_inner(), &animations, &parameters)
            .await
    };
    respond(detached(change).await)
}

#[put("/{playlist}/")]
async fn replace(
    id: web::Path<u64>,
    request: web::Json<ReplacePlaylistRequest>,
    playlists: web::Data<Logic>,
    animations: web::Data<animations::Logic>,
    parameters: web::Data<parameters::Logic>,
) -> HttpResponse {
    let change = async move {
        let replacement = playlists
            .prepare_replacing(request.into_inner(), &animations, &parameters)
            .await?;
        playlists.replace(*id, replacement).await
    };
    respond(detached(change).await)
}

#[delete("/{playlist}/")]
async fn delete(id: web::Path<u64>, playlists: web::Data<Logic>) -> HttpResponse {
    let change = async move { playlists.delete(*id).await };
    respond(detached(change).await)
}

#[post("/{playlist}/entries/")]
async fn append(
    id: web::Path<u64>,
    request: web::Json<AppendEntryRequest>,
    playlists: web::Data<Logic>,
    animations: web::Data<animations::Logic>,
    parameters: web::Data<parameters::Logic>,
) -> HttpResponse {
    let change = async move {
        let entry = playlists
            .prepare_entry(request.into_inner(), &animations, &parameters)
            .await?;
        playlists.append(*id, &entry).await
    };
    respond(detached(change).await)
}

#[put("/{playlist}/entries/{entry}/values/")]
async fn set_values(
    path: web::Path<(u64, u64)>,
    request: web::Json<EntryValuesRequest>,
    playlists: web::Data<Logic>,
) -> HttpResponse {
    let change = async move {
        let (id, entry) = *path;
        playlists.set_values(id, entry, &request.values).await
    };
    respond(detached(change).await)
}

pub fn service() -> Scope {
    web::scope("/playlists")
        .app_data(json_config())
        .service(list)
        .service(create)
        .service(replace)
        .service(delete)
        .service(append)
        .service(set_values)
}
