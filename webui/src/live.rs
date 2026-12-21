//! The state shared by all clients, received from the websocket at `/state/`.

use futures_util::{
    StreamExt,
    future::{AbortHandle, Either, abortable, select},
};
use gloo_net::websocket::{Message, futures::WebSocket};
use gloo_timers::future::TimeoutFuture;
use rustmas_webapi_client::state::{HEARTBEAT_SECONDS, StateUpdate};

/// Waits before connecting again after the connection closed.
const RECONNECT_MS: u32 = 2000;

/// Connects again after hearing nothing for this long.
const SILENCE_MS: u32 = HEARTBEAT_SECONDS * 2500;

pub enum LiveEvent {
    /// The first update of a connection contains the whole state.
    Update {
        update: Box<StateUpdate>,
        first: bool,
    },
    Disconnected,
}

/// Receives the shared state, connecting again when needed, until dropped.
pub struct Live(AbortHandle);

impl Live {
    pub fn follow(url: String, on_event: impl Fn(LiveEvent) + 'static) -> Self {
        let (task, handle) = abortable(async move {
            loop {
                receive(&url, &on_event).await;
                TimeoutFuture::new(RECONNECT_MS).await;
            }
        });
        wasm_bindgen_futures::spawn_local(async move {
            let _ = task.await;
        });
        Self(handle)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Handles one connection until it closes.
async fn receive(url: &str, on_event: &impl Fn(LiveEvent)) {
    let mut socket = match WebSocket::open(url) {
        Ok(socket) => socket,
        Err(e) => return log::error!("Cannot open the state websocket at {url}: {e}"),
    };
    let mut first = true;
    loop {
        let message = match select(socket.next(), TimeoutFuture::new(SILENCE_MS)).await {
            Either::Left((Some(Ok(message)), _)) => message,
            Either::Left(_) | Either::Right(_) => break,
        };
        let Message::Text(text) = message else {
            continue;
        };
        match serde_json::from_str(&text) {
            Ok(update) => on_event(LiveEvent::Update { update, first }),
            Err(e) => {
                log::error!("Cannot read the shared state: {e}");
                break;
            }
        }
        first = false;
    }
    if !first {
        on_event(LiveEvent::Disconnected);
    }
}
