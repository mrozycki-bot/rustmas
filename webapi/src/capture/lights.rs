//! The hold of the active session on the lights. At most one session is active.
//!
//! Setting the lights takes long (up to the confirmation timeout of a reservation), so it happens
//! outside of any lock, and other requests can change things in the meantime. Every change gets a
//! new generation, and only the outcome of the latest one counts.

use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, MutexGuard},
    task::Poll,
    time::Duration,
};

use lightfx::Frame;
use log::info;
use rustmas_animator::{LightsReservation, ShowError};
use tokio::time::{Instant, sleep_until};

use super::storage::SessionId;
use crate::state::SharedState;

/// Keeps adding the idle timeout to the current time from overflowing.
const MAX_IDLE_TIMEOUT: Duration = Duration::from_secs(365 * 24 * 60 * 60);

#[derive(Default)]
struct State {
    active: Option<Active>,
    /// The last number given to an activation or a generation.
    counter: u64,
}

impl State {
    fn next_number(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    fn active_mut(&mut self, session: &SessionId) -> Option<&mut Active> {
        self.active
            .as_mut()
            .filter(|active| active.session == *session)
    }

    fn at_generation(&mut self, generation: u64) -> Option<&mut Active> {
        self.active
            .as_mut()
            .filter(|active| active.generation == generation)
    }
}

struct Active {
    session: SessionId,
    activation: u64,
    reservation: LightsReservation,
    /// Whether the lights show what the expected step needs.
    ready: bool,
    /// Why they don't, if setting them failed.
    error: Option<String>,
    generation: u64,
    /// When the last request of the session ended, or it was activated.
    last_request: Instant,
    /// Requests of the session in progress.
    requests: usize,
}

/// How a session stands with the lights.
#[derive(Debug, Clone, Default)]
pub struct LightsStatus {
    pub active: bool,
    pub ready: bool,
    pub error: Option<String>,
}

type ShowFuture = Pin<Box<dyn Future<Output = Result<(), ShowError>> + Send>>;

/// A frame on its way to the lights.
pub struct PendingShow {
    pub generation: u64,
    outcome: Outcome,
}

enum Outcome {
    Known(Result<(), ShowError>),
    Awaited(ShowFuture),
}

impl PendingShow {
    /// Waits until the lights have confirmed the frame, or it is clear that they won't.
    pub async fn wait(self) -> Result<(), ShowError> {
        match self.outcome {
            Outcome::Known(result) => result,
            Outcome::Awaited(future) => future.await,
        }
    }
}

#[derive(Clone)]
pub struct ActiveSession {
    state: Arc<Mutex<State>>,
    idle_timeout: Duration,
    /// Told when a session loses the lights by itself.
    shared: SharedState,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    // Nothing can panic while holding the lock and leave the state inconsistent.
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl ActiveSession {
    /// `idle_timeout` is how long after its last request the active session loses the lights.
    pub fn new(idle_timeout: Duration, shared: SharedState) -> Self {
        Self {
            state: Arc::default(),
            idle_timeout: idle_timeout.min(MAX_IDLE_TIMEOUT),
            shared,
        }
    }

    /// The active session.
    pub fn holder(&self) -> Option<SessionId> {
        lock(&self.state)
            .active
            .as_ref()
            .map(|active| active.session.clone())
    }

    pub fn status(&self, session: &SessionId) -> LightsStatus {
        lock(&self.state)
            .active_mut(session)
            .map(|active| LightsStatus {
                active: true,
                ready: active.ready,
                error: active.error.clone(),
            })
            .unwrap_or_default()
    }

    /// Makes a session the active one. There must be none, which holding a new reservation
    /// ensures.
    pub fn activate(&self, session: SessionId, reservation: LightsReservation) {
        let activation = {
            let mut state = lock(&self.state);
            let activation = state.next_number();
            let generation = state.next_number();
            info!("Capture session {session} is active");
            state.active = Some(Active {
                session,
                activation,
                reservation,
                ready: false,
                error: None,
                generation,
                last_request: Instant::now(),
                requests: 0,
            });
            activation
        };
        self.watch_for_idleness(activation);
    }

    /// Forgets that the lights of the active session are ready, and anything on its way to them.
    pub fn clear_ready(&self, session: &SessionId) {
        let mut state = lock(&self.state);
        let generation = state.next_number();
        if let Some(active) = state.active_mut(session) {
            active.ready = false;
            active.error = None;
            active.generation = generation;
        }
    }

    /// Ends the activity of a session. The returned reservation still has to be released.
    pub fn take(&self, session: &SessionId) -> Option<LightsReservation> {
        let mut state = lock(&self.state);
        state.active_mut(session)?;
        state.active.take().map(|active| active.reservation)
    }

    /// Starts showing a frame on the lights of the active session, which are not ready until
    /// [`Self::mark_ready`]. `None` if the session isn't active.
    ///
    /// The frame is on its way to the render task when this returns, so that frames reach the
    /// lights in the order of the calls, as long as these don't overlap.
    pub async fn show(&self, session: &SessionId, frame: Frame) -> Option<PendingShow> {
        let (generation, future) = {
            let mut state = lock(&self.state);
            let generation = state.next_number();
            let active = state.active_mut(session)?;
            active.ready = false;
            active.error = None;
            active.generation = generation;
            (generation, active.reservation.show(frame))
        };
        let mut future: ShowFuture = Box::pin(future);
        // The first poll sends the frame to the render task.
        let first =
            std::future::poll_fn(|context| Poll::Ready(future.as_mut().poll(context))).await;
        let outcome = match first {
            Poll::Ready(result) => Outcome::Known(result),
            Poll::Pending => Outcome::Awaited(future),
        };
        Some(PendingShow {
            generation,
            outcome,
        })
    }

    /// Whether nothing has changed the lights since the frame of `generation` was sent.
    pub fn is_current(&self, generation: u64) -> bool {
        lock(&self.state).at_generation(generation).is_some()
    }

    /// Records that the lights show the frame of `generation`. `false` if that frame is outdated.
    pub fn mark_ready(&self, generation: u64) -> bool {
        match lock(&self.state).at_generation(generation) {
            Some(active) => {
                active.ready = true;
                true
            }
            None => false,
        }
    }

    /// Records why the lights don't show the frame of `generation`, unless that one is outdated.
    pub fn report_error(&self, generation: u64, error: &ShowError) {
        if let Some(active) = lock(&self.state).at_generation(generation) {
            active.error = Some(error.to_string());
        }
    }

    /// Counts a request of a session. The idle timeout doesn't run while it is in progress, and
    /// starts again when the returned guard is dropped.
    pub fn request(&self, session: &SessionId) -> RequestGuard {
        let activation = lock(&self.state).active_mut(session).map(|active| {
            active.requests += 1;
            active.last_request = Instant::now();
            active.activation
        });
        RequestGuard {
            state: self.state.clone(),
            activation,
        }
    }

    /// Releases the lights once the activation has been idle for too long.
    fn watch_for_idleness(&self, activation: u64) {
        let state = self.state.clone();
        let timeout = self.idle_timeout;
        let shared = self.shared.clone();
        tokio::spawn(async move {
            loop {
                let next = {
                    let mut state = lock(&state);
                    let Some(active) = state
                        .active
                        .as_ref()
                        .filter(|active| active.activation == activation)
                    else {
                        return;
                    };
                    let now = Instant::now();
                    let idle_since = if active.requests > 0 {
                        now
                    } else {
                        active.last_request
                    };
                    if now < idle_since + timeout {
                        Ok(idle_since + timeout)
                    } else {
                        Err(state.active.take())
                    }
                };
                match next {
                    Ok(deadline) => sleep_until(deadline).await,
                    Err(idle) => {
                        if let Some(idle) = idle {
                            info!(
                                "Capture session {} has been idle for too long, releasing the \
                                 lights",
                                idle.session
                            );
                            idle.reservation.release().await;
                            shared.captures_changed();
                        }
                        return;
                    }
                }
            }
        });
    }
}

pub struct RequestGuard {
    state: Arc<Mutex<State>>,
    activation: Option<u64>,
}

impl Drop for RequestGuard {
    fn drop(&mut self) {
        let mut state = lock(&self.state);
        if let Some(active) = state
            .active
            .as_mut()
            .filter(|active| Some(active.activation) == self.activation)
        {
            active.requests -= 1;
            active.last_request = Instant::now();
        }
    }
}
