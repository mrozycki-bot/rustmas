//! Reserving the lights, so that frames can be shown on them without animations interfering.
//!
//! The controller's render task is the only writer to the lights. A [`LightsReservation`] sends
//! it commands, and while a reservation exists the render task sends no frames of its own.

use std::{
    future::{Future, poll_fn},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use animation_api::event::Event;
use lightfx::{Color, Frame};
use rustmas_light_client::{LightClientError, combined::CombinedLightClient};
use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, sleep_until, timeout_at},
};

/// How long [`LightsReservation::show`] keeps trying by default. It outlasts the longest pause
/// the light clients make before reconnecting.
pub const DEFAULT_CONFIRMATION_TIMEOUT: Duration = Duration::from_secs(10);

/// Pause between attempts to show a frame.
const RETRY_PAUSE: Duration = Duration::from_millis(500);

/// How long after the deadline `show` still waits for the render task, which normally answers by
/// the deadline. Only matters if the render task is stuck in some other send.
const ANSWER_GRACE: Duration = Duration::from_secs(1);

/// Why a frame could not be shown on reserved lights.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ShowError {
    #[error("the lights did not accept the frame: {reason}")]
    NotConfirmed { reason: String },

    #[error("the lights have been released")]
    Released,

    #[error("a newer frame replaced this one before the lights accepted it")]
    Superseded,

    #[error("the render task has stopped")]
    RenderTaskStopped,
}

pub(crate) enum LightsCommand {
    Show(ShowRequest),
    /// A reservation has been released. The sender is answered once the render task has no frame
    /// of that reservation left to send.
    Released(Option<oneshot::Sender<()>>),
}

pub(crate) struct ShowRequest {
    reservation: u64,
    frame: Frame,
    deadline: Instant,
    reply: oneshot::Sender<Result<(), ShowError>>,
}

impl ShowRequest {
    fn answer(self, result: Result<(), ShowError>) {
        // Nobody listens if the caller has given up.
        let _ = self.reply.send(result);
    }
}

struct Gate {
    /// ID of the current reservation.
    holder: Option<u64>,
    /// ID of the most recent reservation.
    issued: u64,
    /// Events on their way to the animation. They are here so that releasing the lights can
    /// discard the ones which arrived while the lights were reserved.
    events: mpsc::Receiver<Event>,
}

impl Gate {
    /// `None` while reserved. Otherwise a value which changes with every reservation.
    fn free_since(&self) -> Option<u64> {
        self.holder.is_none().then_some(self.issued)
    }
}

/// What the controller, its tasks and a reservation share and can access without waiting.
///
/// A reservation is only created while holding the lock of the controller's state, so whoever
/// holds that lock and finds the lights free knows that they stay free until it unlocks. They can
/// be released at any time.
pub(crate) struct Shared {
    gate: Mutex<Gate>,
    point_count: AtomicUsize,
}

impl Shared {
    pub(crate) fn new(events: mpsc::Receiver<Event>, point_count: usize) -> Self {
        Self {
            gate: Mutex::new(Gate {
                holder: None,
                issued: 0,
                events,
            }),
            point_count: AtomicUsize::new(point_count),
        }
    }

    fn gate(&self) -> MutexGuard<'_, Gate> {
        // Nothing can panic while holding the lock and leave the gate inconsistent.
        self.gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn point_count(&self) -> usize {
        self.point_count.load(Ordering::SeqCst)
    }

    pub(crate) fn set_point_count(&self, point_count: usize) {
        self.point_count.store(point_count, Ordering::SeqCst);
    }

    pub(crate) fn is_reserved(&self) -> bool {
        self.gate().holder.is_some()
    }

    fn is_held_by(&self, reservation: u64) -> bool {
        self.gate().holder == Some(reservation)
    }

    /// Returns the ID of the new reservation, or `None` if there already is one.
    fn acquire(&self) -> Option<u64> {
        let mut gate = self.gate();
        if gate.holder.is_some() {
            return None;
        }
        gate.issued += 1;
        gate.holder = Some(gate.issued);
        gate.holder
    }

    /// Returns `false` if the reservation had been released already.
    fn release(&self, reservation: u64) -> bool {
        let mut gate = self.gate();
        if gate.holder != Some(reservation) {
            return false;
        }
        while gate.events.try_recv().is_ok() {}
        gate.holder = None;
        true
    }

    /// Waits for an event which should reach the animation. Pass the returned token to
    /// [`Self::is_still_wanted`] right before delivering it. Returns `None` once there can be no
    /// more events.
    pub(crate) async fn next_event(&self) -> Option<(Event, u64)> {
        loop {
            let (event, free_since) = poll_fn(|cx| {
                let mut gate = self.gate();
                let free_since = gate.free_since();
                gate.events
                    .poll_recv(cx)
                    .map(|event| event.map(|event| (event, free_since)))
            })
            .await?;

            if let Some(token) = free_since {
                return Some((event, token));
            }
        }
    }

    /// Whether the lights have not been reserved since the event was received.
    pub(crate) fn is_still_wanted(&self, token: u64) -> bool {
        self.gate().free_since() == Some(token)
    }
}

/// Exclusive use of the lights, created by `Controller::reserve_lights`.
///
/// While it exists, the animation is paused, events are dropped and the animation cannot be
/// changed. Releasing or dropping it gives the lights back to the animation.
pub struct LightsReservation {
    id: u64,
    shared: Arc<Shared>,
    commands: mpsc::UnboundedSender<LightsCommand>,
    endpoint_count: usize,
    confirmation_timeout: Duration,
}

impl std::fmt::Debug for LightsReservation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LightsReservation")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl LightsReservation {
    /// Creates a reservation if there is none. The caller must hold the lock of the controller's
    /// state.
    pub(crate) fn acquire(
        shared: &Arc<Shared>,
        commands: &mpsc::UnboundedSender<LightsCommand>,
        endpoint_count: usize,
        confirmation_timeout: Duration,
    ) -> Option<Self> {
        Some(Self {
            id: shared.acquire()?,
            shared: shared.clone(),
            commands: commands.clone(),
            endpoint_count,
            confirmation_timeout,
        })
    }

    /// Number of physical light endpoints. The visualizer is not one.
    pub fn endpoint_count(&self) -> usize {
        self.endpoint_count
    }

    /// Shows a frame, padded with black pixels to at least the controller's point count and to
    /// the length of the longest frame sent to the lights so far.
    ///
    /// Resolves with `Ok` once every physical endpoint has accepted the frame in the same
    /// attempt, or right away if there are no endpoints. Failed attempts are repeated until the
    /// confirmation timeout, which starts when the future is first polled. Each attempt tries
    /// every endpoint, even one whose client is waiting before reconnecting.
    ///
    /// The future does not borrow the reservation, so the lights can be released while it is
    /// pending, which resolves it with [`ShowError::Released`]. Showing another frame resolves it
    /// with [`ShowError::Superseded`]. Dropping it stops the attempts, but a frame which is being
    /// sent at that moment may still reach the lights.
    pub fn show(&self, frame: Frame) -> impl Future<Output = Result<(), ShowError>> + Send + use<> {
        let reservation = self.id;
        let commands = self.commands.clone();
        let confirmation_timeout = self.confirmation_timeout;
        let frame = pad(frame, self.shared.point_count());

        async move {
            let deadline = Instant::now() + confirmation_timeout;
            let (reply, answer) = oneshot::channel();
            commands
                .send(LightsCommand::Show(ShowRequest {
                    reservation,
                    frame,
                    deadline,
                    reply,
                }))
                .map_err(|_| ShowError::RenderTaskStopped)?;

            match timeout_at(deadline + ANSWER_GRACE, answer).await {
                Ok(Ok(result)) => result,
                Ok(Err(_)) => Err(ShowError::RenderTaskStopped),
                Err(_) => Err(ShowError::NotConfirmed {
                    reason: "the render task is busy and did not send the frame in time".into(),
                }),
            }
        }
    }

    /// Gives the lights back to the animation.
    ///
    /// The animation can be changed as soon as this is first polled. It returns once the render
    /// task is done with this reservation, so that none of its frames is still being sent.
    /// Dropping the reservation releases it too, without waiting for that.
    pub async fn release(self) {
        self.shared.release(self.id);
        let (done, wait) = oneshot::channel();
        if self
            .commands
            .send(LightsCommand::Released(Some(done)))
            .is_ok()
        {
            // An error means that the render task has stopped, so nothing is being sent.
            let _ = wait.await;
        }
    }
}

impl Drop for LightsReservation {
    fn drop(&mut self) {
        if self.shared.release(self.id) {
            // Wakes the render task, which may be waiting to retry a frame.
            let _ = self.commands.send(LightsCommand::Released(None));
        }
    }
}

fn pad(frame: Frame, length: usize) -> Frame {
    let mut pixels: Vec<_> = frame.pixels_iter().copied().collect();
    if pixels.len() < length {
        pixels.resize(length, Color::black());
    }
    Frame::from_vec(pixels)
}

/// The lights as the render task sees them.
pub(crate) struct Lights {
    pub(crate) client: CombinedLightClient,
    /// Length of the longest frame sent so far.
    longest: usize,
}

impl Lights {
    pub(crate) fn new(client: CombinedLightClient) -> Self {
        Self { client, longest: 0 }
    }

    /// Prepares a frame for sending. Lights beyond the end of a frame keep their color, so it is
    /// padded with black pixels to the length of the longest one sent before.
    pub(crate) fn cover(&mut self, frame: &mut Frame) {
        let length = frame.pixels_iter().count();
        if length < self.longest {
            *frame = pad(frame.clone(), self.longest);
        } else {
            self.longest = length;
        }
    }
}

fn acknowledge(done: Option<oneshot::Sender<()>>) {
    if let Some(done) = done {
        let _ = done.send(());
    }
}

/// Executes a command in the render task.
pub(crate) async fn execute(
    command: LightsCommand,
    lights: &mut Lights,
    shared: &Shared,
    commands: &mut mpsc::UnboundedReceiver<LightsCommand>,
) {
    match command {
        LightsCommand::Released(done) => acknowledge(done),
        LightsCommand::Show(request) => deliver(request, lights, shared, commands).await,
    }
}

/// Sends a frame until all endpoints accept it, while staying responsive to further commands
/// between the attempts.
async fn deliver(
    mut request: ShowRequest,
    lights: &mut Lights,
    shared: &Shared,
    commands: &mut mpsc::UnboundedReceiver<LightsCommand>,
) {
    let mut first_failure: Option<String> = None;

    'attempts: loop {
        // Checked before every attempt, so that no attempt starts after a release.
        if !shared.is_held_by(request.reservation) {
            return request.answer(Err(ShowError::Released));
        }
        if request.reply.is_closed() {
            return;
        }

        lights.cover(&mut request.frame);
        let result = {
            let send = lights.client.display_frame_on_all(&request.frame);
            tokio::pin!(send);
            tokio::select! {
                biased;
                result = &mut send => result,
                () = sleep_until(request.deadline) => {
                    let reason = first_failure
                        .unwrap_or_else(|| "the lights did not answer in time".into());
                    let _ = request.reply.send(Err(ShowError::NotConfirmed { reason }));
                    // Not cancelled, as a partly written frame could corrupt the connection.
                    let _ = send.await;
                    return;
                }
            }
        };
        let failure = match result {
            Ok(()) => return request.answer(Ok(())),
            Err(LightClientError::ConnectionLost { reason }) => reason,
            Err(e) => e.to_string(),
        };

        // The reason can change between attempts, and the first one may say the most.
        let reason = match &first_failure {
            Some(first) if *first != failure => format!("{first}; last attempt: {failure}"),
            _ => failure.clone(),
        };
        first_failure.get_or_insert(failure);

        let retry_at = (Instant::now() + RETRY_PAUSE).min(request.deadline);
        loop {
            tokio::select! {
                () = sleep_until(retry_at) => break,
                () = request.reply.closed() => return,
                Some(command) = commands.recv() => match command {
                    LightsCommand::Released(done) => {
                        acknowledge(done);
                        if !shared.is_held_by(request.reservation) {
                            return request.answer(Err(ShowError::Released));
                        }
                    }
                    LightsCommand::Show(newer) => {
                        if !shared.is_held_by(newer.reservation) {
                            newer.answer(Err(ShowError::Released));
                        } else if !newer.reply.is_closed() {
                            let error = if shared.is_held_by(request.reservation) {
                                ShowError::Superseded
                            } else {
                                ShowError::Released
                            };
                            std::mem::replace(&mut request, newer).answer(Err(error));
                            first_failure = None;
                            continue 'attempts;
                        }
                    }
                },
            }
        }

        if Instant::now() >= request.deadline {
            return request.answer(Err(ShowError::NotConfirmed { reason }));
        }
    }
}
