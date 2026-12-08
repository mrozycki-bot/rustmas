use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use log::{info, warn};
use tokio::sync::Mutex;

use crate::{LightClient, LightClientError};

#[derive(Clone, Copy, Debug)]
pub struct BackoffConfig {
    pub start_delay: Duration,
    pub max_delay: Duration,
}

impl Default for BackoffConfig {
    fn default() -> Self {
        Self {
            start_delay: Duration::milliseconds(125),
            max_delay: Duration::seconds(1),
        }
    }
}

impl BackoffConfig {
    pub fn slow() -> Self {
        Self {
            start_delay: Duration::seconds(1),
            max_delay: Duration::seconds(8),
        }
    }
}

#[derive(PartialEq)]
enum ConnectionStatus {
    Healthy,
    IntermittentFailure,
    ProlongedFailure,
}

struct BackoffState {
    status: ConnectionStatus,
    delay: Duration,
    next_check: DateTime<Utc>,
}

pub struct BackoffDecorator<T: LightClient> {
    inner: T,
    start_delay: Duration,
    max_delay: Duration,
    state: Mutex<BackoffState>,
}

impl<T: LightClient> BackoffDecorator<T> {
    pub fn new(light_client: T, config: BackoffConfig) -> BackoffDecorator<T> {
        Self {
            inner: light_client,
            start_delay: config.start_delay,
            max_delay: config.max_delay,
            state: Mutex::new(BackoffState {
                status: ConnectionStatus::Healthy,
                delay: config.start_delay,
                next_check: Utc::now(),
            }),
        }
    }

    fn mark_healthy(&self, state: &mut BackoffState, now: DateTime<Utc>) {
        if state.status != ConnectionStatus::Healthy {
            info!("Regained connection to lights");
        }
        state.status = ConnectionStatus::Healthy;
        state.delay = self.start_delay;
        state.next_check = now;
    }
}

#[async_trait]
impl<T> LightClient for BackoffDecorator<T>
where
    T: LightClient + Send + Sync,
{
    async fn display_frame(&self, frame: &lightfx::Frame) -> Result<(), LightClientError> {
        let mut state = self.state.lock().await;
        let now = Utc::now();
        if now < state.next_check && state.status != ConnectionStatus::Healthy {
            return Err(LightClientError::ConnectionLost {
                reason: "Waiting to reconnect".into(),
            });
        }

        match self.inner.display_frame(frame).await {
            Ok(_) => {
                self.mark_healthy(&mut state, now);
                Ok(())
            }
            Err(LightClientError::ConnectionLost { reason }) => {
                state.next_check = now + state.delay;
                if state.delay < self.max_delay {
                    state.status = ConnectionStatus::IntermittentFailure;
                    warn!(
                        "Failed to send frame to remote lights, will retry in {:.2} seconds; reason: {}",
                        state.delay.num_milliseconds() as f64 / 1000.0,
                        reason
                    );
                } else if state.status != ConnectionStatus::ProlongedFailure {
                    state.status = ConnectionStatus::ProlongedFailure;
                    warn!(
                        "Lost connection to lights, will continue retrying every {:.2} seconds; reason: {}",
                        self.max_delay.num_milliseconds() as f64 / 1000.0,
                        reason
                    );
                }
                state.delay = (state.delay * 2).min(self.max_delay);
                Err(LightClientError::ConnectionLost { reason })
            }
            Err(LightClientError::ProcessExited) => {
                warn!("Light client exited, exiting");
                Err(LightClientError::ProcessExited)
            }
            _ => Err(LightClientError::Unlikely),
        }
    }

    /// Sends the frame even while waiting to reconnect. Success marks the connection as healthy.
    /// A failure doesn't change when [`LightClient::display_frame`] tries next, and isn't logged,
    /// as the caller may repeat such attempts often.
    async fn display_frame_now(&self, frame: &lightfx::Frame) -> Result<(), LightClientError> {
        let mut state = self.state.lock().await;
        let result = self.inner.display_frame_now(frame).await;
        if result.is_ok() {
            self.mark_healthy(&mut state, Utc::now());
        }
        result
    }
}

pub trait WithBackoff: Sized + LightClient {
    fn with_backoff(self, config: BackoffConfig) -> BackoffDecorator<Self> {
        BackoffDecorator::new(self, config)
    }

    fn with_default_backoff(self) -> BackoffDecorator<Self> {
        Self::with_backoff(self, Default::default())
    }

    fn with_slow_backoff(self) -> BackoffDecorator<Self> {
        Self::with_backoff(self, BackoffConfig::slow())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicUsize, Ordering},
    };

    /// Answers with the result which is currently set and counts the frames it received.
    #[derive(Clone)]
    struct Switchable {
        result: Arc<StdMutex<Result<(), LightClientError>>>,
        frames: Arc<AtomicUsize>,
    }

    impl Switchable {
        fn failing() -> Self {
            Self {
                result: Arc::new(StdMutex::new(lost("unplugged"))),
                frames: Arc::default(),
            }
        }

        fn set(&self, result: Result<(), LightClientError>) {
            *self.result.lock().unwrap() = result;
        }

        fn frames(&self) -> usize {
            self.frames.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl LightClient for Switchable {
        async fn display_frame(&self, _frame: &lightfx::Frame) -> Result<(), LightClientError> {
            self.frames.fetch_add(1, Ordering::SeqCst);
            self.result.lock().unwrap().clone()
        }
    }

    fn lost(reason: &str) -> Result<(), LightClientError> {
        Err(LightClientError::ConnectionLost {
            reason: reason.into(),
        })
    }

    fn frame() -> lightfx::Frame {
        lightfx::Frame::new_black(1)
    }

    /// A client which, after one failure, waits for an hour: far longer than any test runs.
    async fn waiting_to_reconnect() -> (BackoffDecorator<Switchable>, Switchable) {
        let inner = Switchable::failing();
        let client = BackoffDecorator::new(
            inner.clone(),
            BackoffConfig {
                start_delay: Duration::hours(1),
                max_delay: Duration::hours(4),
            },
        );
        assert_eq!(client.display_frame(&frame()).await, lost("unplugged"));
        assert_eq!(
            client.display_frame(&frame()).await,
            lost("Waiting to reconnect")
        );
        assert_eq!(inner.frames(), 1);
        (client, inner)
    }

    async fn schedule(client: &BackoffDecorator<Switchable>) -> (bool, Duration, DateTime<Utc>) {
        let state = client.state.lock().await;
        (
            state.status == ConnectionStatus::Healthy,
            state.delay,
            state.next_check,
        )
    }

    #[tokio::test]
    async fn sending_now_tries_while_waiting_and_failures_leave_the_backoff_alone() {
        let (client, inner) = waiting_to_reconnect().await;
        let before = schedule(&client).await;

        for _ in 0..5 {
            assert_eq!(client.display_frame_now(&frame()).await, lost("unplugged"));
        }
        inner.set(Err(LightClientError::ProcessExited));
        assert_eq!(
            client.display_frame_now(&frame()).await,
            Err(LightClientError::ProcessExited)
        );

        assert_eq!(inner.frames(), 7);
        assert_eq!(schedule(&client).await, before);
        // The ordinary path still waits.
        inner.set(Ok(()));
        assert_eq!(
            client.display_frame(&frame()).await,
            lost("Waiting to reconnect")
        );
        assert_eq!(inner.frames(), 7);
    }

    #[tokio::test]
    async fn sending_now_successfully_ends_the_waiting() {
        let (client, inner) = waiting_to_reconnect().await;
        inner.set(Ok(()));

        assert_eq!(client.display_frame_now(&frame()).await, Ok(()));

        let (healthy, delay, _) = schedule(&client).await;
        assert!(healthy);
        assert_eq!(delay, Duration::hours(1));
        assert_eq!(client.display_frame(&frame()).await, Ok(()));
        assert_eq!(inner.frames(), 3);
    }

    #[tokio::test]
    async fn failing_to_send_now_does_not_start_waiting() {
        let inner = Switchable::failing();
        let client = BackoffDecorator::new(inner.clone(), BackoffConfig::slow());
        let before = schedule(&client).await;

        assert_eq!(client.display_frame_now(&frame()).await, lost("unplugged"));

        assert_eq!(schedule(&client).await, before);
        assert_eq!(client.display_frame(&frame()).await, lost("unplugged"));
        assert_eq!(inner.frames(), 2);
    }
}
