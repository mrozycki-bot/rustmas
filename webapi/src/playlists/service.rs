use actix_web::{HttpResponse, Scope, delete, get, http::StatusCode, post, put, web};
use serde::Serialize;
use webapi_model::playlists::{
    AppendEntryRequest, CreatePlaylistRequest, EntryValuesRequest, ListPlaylistsResponse, Playlist,
    ReplacePlaylistRequest,
};

use super::{Logic, PlaylistError};
use crate::{
    AnimationController,
    animations::{self, LogicError as AnimationError},
    parameters,
    program::Program,
    requests::{detached, error_response, json_config},
    schedule,
    state::SharedState,
};

/// The HTTP status to answer with.
pub fn status(error: &PlaylistError) -> StatusCode {
    match error {
        PlaylistError::NoSuchPlaylist | PlaylistError::NoSuchEntry => StatusCode::NOT_FOUND,
        PlaylistError::Scheduled => StatusCode::CONFLICT,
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

/// Makes a change of a playlist, tells everyone and the one who may be playing it.
async fn change(
    change: impl Future<Output = Result<Playlist, PlaylistError>>,
    controller: &AnimationController,
    program: &Program,
    state: &SharedState,
) -> Result<Playlist, PlaylistError> {
    let controller = controller.lock().await;
    let playlist = change.await?;
    state.playlists_changed();
    program.playlist_changed(&controller, &playlist);
    Ok(playlist)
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
    state: web::Data<SharedState>,
) -> HttpResponse {
    let create = async move {
        let playlist = playlists
            .create(request.into_inner(), &animations, &parameters)
            .await?;
        state.playlists_changed();
        Ok(playlist)
    };
    respond(detached(create).await)
}

#[put("/{playlist}/")]
async fn replace(
    id: web::Path<u64>,
    request: web::Json<ReplacePlaylistRequest>,
    playlists: web::Data<Logic>,
    (animations, parameters): (web::Data<animations::Logic>, web::Data<parameters::Logic>),
    controller: web::Data<AnimationController>,
    program: web::Data<Program>,
    state: web::Data<SharedState>,
) -> HttpResponse {
    let replace = async move {
        let replacement = playlists
            .prepare_replacing(request.into_inner(), &animations, &parameters)
            .await?;
        let replace = playlists.replace(*id, replacement);
        change(replace, &controller, &program, &state).await
    };
    respond(detached(replace).await)
}

#[delete("/{playlist}/")]
async fn delete(
    id: web::Path<u64>,
    playlists: web::Data<Logic>,
    schedule: web::Data<schedule::Logic>,
    controller: web::Data<AnimationController>,
    program: web::Data<Program>,
    state: web::Data<SharedState>,
) -> HttpResponse {
    let delete = async move {
        let controller = controller.lock().await;
        if schedule.uses_playlist(*id) {
            return Err(PlaylistError::Scheduled);
        }
        playlists.delete(*id).await?;
        state.playlists_changed();
        program.playlist_deleted(&controller, *id);
        Ok(())
    };
    respond(detached(delete).await)
}

#[post("/{playlist}/entries/")]
async fn append(
    id: web::Path<u64>,
    request: web::Json<AppendEntryRequest>,
    playlists: web::Data<Logic>,
    (animations, parameters): (web::Data<animations::Logic>, web::Data<parameters::Logic>),
    controller: web::Data<AnimationController>,
    program: web::Data<Program>,
    state: web::Data<SharedState>,
) -> HttpResponse {
    let append = async move {
        let entry = playlists
            .prepare_entry(request.into_inner(), &animations, &parameters)
            .await?;
        let append = playlists.append(*id, &entry);
        change(append, &controller, &program, &state).await
    };
    respond(detached(append).await)
}

#[put("/{playlist}/entries/{entry}/values/")]
async fn set_values(
    path: web::Path<(u64, u64)>,
    request: web::Json<EntryValuesRequest>,
    playlists: web::Data<Logic>,
    controller: web::Data<AnimationController>,
    program: web::Data<Program>,
    state: web::Data<SharedState>,
) -> HttpResponse {
    let set_values = async move {
        let (id, entry) = *path;
        let set_values = playlists.set_values(id, entry, &request.values);
        change(set_values, &controller, &program, &state).await
    };
    respond(detached(set_values).await)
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
