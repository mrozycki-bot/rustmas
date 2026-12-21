use std::time::Duration;

use actix_web::{HttpRequest, HttpResponse, Scope, get, web};
use actix_ws::{Message, MessageStream, Session};
use tokio::{
    sync::watch,
    time::{Instant, sleep_until, timeout},
};
use webapi_model::state::HEARTBEAT_SECONDS;

use super::{SharedState, shared::State};

const HEARTBEAT: Duration = Duration::from_secs(HEARTBEAT_SECONDS as u64);

/// Gives up on a client which takes this long to accept a message.
const SEND_TIMEOUT: Duration = Duration::from_secs(30);

/// Gives up on a client which hasn't even answered pings for this long.
const SILENCE_TIMEOUT: Duration = Duration::from_secs(100);

/// Sends the state until the client is gone. A slow client skips states instead of falling
/// behind, as each message is made from the state at the time it is sent.
async fn send_state(
    mut session: Session,
    mut messages: MessageStream,
    mut state: watch::Receiver<State>,
) {
    let mut seen = None;
    let mut last_heard = Instant::now();
    loop {
        let update = {
            let state = state.borrow_and_update();
            let update = state.since(seen);
            seen = Some(state.revision());
            serde_json::to_string(&update)
        };
        let update = match update {
            Ok(update) => update,
            Err(e) => {
                log::error!("Cannot serialize the state: {e}");
                break;
            }
        };
        if !matches!(
            timeout(SEND_TIMEOUT, session.text(update)).await,
            Ok(Ok(()))
        ) {
            return;
        }

        let heartbeat = Instant::now() + HEARTBEAT;
        loop {
            tokio::select! {
                changed = state.changed() => match changed {
                    Ok(()) => break,
                    Err(_) => return,
                },
                message = messages.recv() => {
                    last_heard = Instant::now();
                    match message {
                        Some(Ok(Message::Ping(data))) => {
                            if session.pong(&data).await.is_err() {
                                return;
                            }
                        }
                        Some(Ok(Message::Close(_))) => {
                            let _ = session.close(None).await;
                            return;
                        }
                        Some(Ok(_)) => {}
                        Some(Err(_)) | None => return,
                    }
                },
                // Then sends an update without changes.
                () = sleep_until(heartbeat) => {
                    if last_heard.elapsed() > SILENCE_TIMEOUT || session.ping(b"").await.is_err() {
                        return;
                    }
                    break;
                },
            }
        }
    }
}

#[get("/")]
async fn get(
    request: HttpRequest,
    body: web::Payload,
    state: web::Data<SharedState>,
) -> Result<HttpResponse, actix_web::Error> {
    let (response, session, messages) = actix_ws::handle(&request, body)?;
    actix_web::rt::spawn(send_state(session, messages, state.subscribe()));
    Ok(response)
}

pub fn service() -> Scope {
    web::scope("/state").service(get)
}
