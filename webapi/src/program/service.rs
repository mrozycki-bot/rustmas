use actix_web::{HttpResponse, Scope, http::StatusCode, post, web};
use webapi_model::playlists::PlayRequest;

use super::{Program, ProgramError};
use crate::{
    playlists,
    requests::{detached, error_response, json_config},
};

fn respond(result: Result<Result<(), ProgramError>, String>) -> HttpResponse {
    let error = match result {
        Ok(Ok(())) => return HttpResponse::Ok().json(()),
        Ok(Err(error)) => error,
        Err(reason) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, reason),
    };
    let status = match &error {
        ProgramError::NotPlaying | ProgramError::Superseded => StatusCode::PRECONDITION_FAILED,
        ProgramError::LightsReserved => StatusCode::CONFLICT,
        ProgramError::NothingPlayable => StatusCode::NOT_ACCEPTABLE,
        ProgramError::Animation(_) => StatusCode::NOT_ACCEPTABLE,
        ProgramError::Playlist(e) => playlists::status(e),
        ProgramError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    error_response(status, error)
}

#[post("/play/")]
async fn play(request: web::Json<PlayRequest>, program: web::Data<Program>) -> HttpResponse {
    let change = async move { program.play(request.playlist_id, request.entry_id).await };
    respond(detached(change).await)
}

#[post("/next/")]
async fn next(program: web::Data<Program>) -> HttpResponse {
    respond(detached(async move { program.next().await }).await)
}

#[post("/previous/")]
async fn previous(program: web::Data<Program>) -> HttpResponse {
    respond(detached(async move { program.previous().await }).await)
}

#[post("/pause/")]
async fn pause(program: web::Data<Program>) -> HttpResponse {
    respond(detached(async move { program.set_paused(true).await }).await)
}

#[post("/continue/")]
async fn go_on(program: web::Data<Program>) -> HttpResponse {
    respond(detached(async move { program.set_paused(false).await }).await)
}

pub fn service() -> Scope {
    web::scope("/program")
        .app_data(json_config())
        .service(play)
        .service(next)
        .service(previous)
        .service(pause)
        .service(go_on)
}
