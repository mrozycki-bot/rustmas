use std::{error::Error, path::Path};

use async_trait::async_trait;
use futures_util::future::{join, join_all};
use itertools::Itertools;
use log::{error, info};
use url::Url;

use crate::{
    LightClient, LightClientError, LightsConfig, LightsEndpoint,
    backoff_decorator::WithBackoff,
    config::{ByteOrder, TtyLightsConfig},
    protocols::{
        HttpLightClient, ProtocolLightClient, TcpLightClient, TtyLightClient, UdpLightClient,
    },
};

type BoxedClient = Box<dyn LightClient + Send + Sync>;

/// The outcome of [`CombinedLightClient::display_frame_for_playback`].
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackReport {
    /// What [`LightClient::display_frame`] returns for such a send.
    pub result: Result<(), LightClientError>,
    /// Whether every physical endpoint accepted the frame. `true` with zero endpoints.
    pub all_endpoints_accepted: bool,
}

/// Several light clients behind one `LightClient`.
///
/// Endpoints are physical light controllers. Observers (such as the visualizer's feedback
/// client) receive the same frames but are not lights.
pub struct CombinedLightClient {
    endpoints: Vec<BoxedClient>,
    observers: Vec<BoxedClient>,
}

impl CombinedLightClient {
    pub fn builder() -> CombinedLightClientBuilder {
        CombinedLightClientBuilder::new()
    }

    /// Number of physical endpoints. Observers are not counted.
    pub fn endpoint_count(&self) -> usize {
        self.endpoints.len()
    }

    /// Sends the frame to every endpoint and observer concurrently.
    ///
    /// Returns `Ok` only if every endpoint accepted the frame. Observer results are ignored.
    /// With zero endpoints this is `Ok`, and observers still receive the frame.
    ///
    /// Every endpoint is really tried (see [`LightClient::display_frame_now`]).
    pub async fn display_frame_on_all(
        &self,
        frame: &lightfx::Frame,
    ) -> Result<(), LightClientError> {
        let endpoints = join_all(self.endpoints.iter().map(|c| c.display_frame_now(frame)));
        let observers = join_all(self.observers.iter().map(|c| c.display_frame(frame)));
        let (endpoint_results, _observer_results) = join(endpoints, observers).await;

        let failures: Vec<String> = endpoint_results
            .into_iter()
            .enumerate()
            .filter_map(|(i, result)| result.err().map(|e| format!("endpoint {}: {e}", i + 1)))
            .collect();
        if failures.is_empty() {
            Ok(())
        } else {
            Err(LightClientError::ConnectionLost {
                reason: failures.join("; "),
            })
        }
    }

    /// Sends the frame like [`LightClient::display_frame`], and also reports whether every
    /// physical endpoint accepted it.
    pub async fn display_frame_for_playback(&self, frame: &lightfx::Frame) -> PlaybackReport {
        let futures: Vec<_> = self
            .endpoints
            .iter()
            .chain(self.observers.iter())
            .map(|client| client.display_frame(frame))
            .collect();
        let total = futures.len();
        let results = join_all(futures).await;
        let all_endpoints_accepted = results[..self.endpoints.len()].iter().all(Result::is_ok);
        let errors: Vec<_> = results.into_iter().flat_map(|r| r.err()).collect();

        let result = if errors.len() == total {
            if errors.iter().all(|e| *e == LightClientError::ProcessExited) {
                Err(LightClientError::ProcessExited)
            } else {
                Err(LightClientError::ConnectionLost {
                    reason: Itertools::intersperse(
                        errors.iter().map(|e| e.to_string()),
                        "; ".to_string(),
                    )
                    .collect(),
                })
            }
        } else {
            Ok(())
        };

        PlaybackReport {
            result,
            all_endpoints_accepted,
        }
    }
}

#[async_trait]
impl LightClient for CombinedLightClient {
    /// Succeeds if any endpoint or observer succeeds.
    async fn display_frame(&self, frame: &lightfx::Frame) -> Result<(), LightClientError> {
        self.display_frame_for_playback(frame).await.result
    }
}

#[derive(Default)]
pub struct CombinedLightClientBuilder {
    endpoints: Vec<BoxedClient>,
    observers: Vec<BoxedClient>,
}

impl CombinedLightClientBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a physical endpoint.
    pub fn with(mut self, client: impl LightClient + Send + Sync + 'static) -> Self {
        self.endpoints.push(Box::new(client));
        self
    }

    /// Adds an observer: it receives every frame but is not counted as a light.
    pub fn with_observer(mut self, client: impl LightClient + Send + Sync + 'static) -> Self {
        self.observers.push(Box::new(client));
        self
    }

    pub fn with_config(mut self, configs: &[LightsConfig]) -> Result<Self, Box<dyn Error>> {
        for config in configs.iter() {
            match &config.endpoint {
                LightsEndpoint::Remote(url) => match url.scheme() {
                    "http" => self = self.http_lights(url, config.byte_order),
                    "tcp" => self = self.tcp_lights(url, config.byte_order),
                    "udp" => self = self.udp_lights(url, config.byte_order),
                    scheme => {
                        error!("Unknown remote client protocol, ignoring");
                        Err(format!("Unknown remote client protocol: {scheme}"))?
                    }
                },
                LightsEndpoint::Tty(TtyLightsConfig::Detect) => {
                    self = self.local_lights(config.byte_order)?
                }
                LightsEndpoint::Tty(TtyLightsConfig::Path(path)) => {
                    self = self.local_lights_at(path, config.byte_order)?
                }
            }
        }
        Ok(self)
    }

    pub fn http_lights(self, url: &Url, byte_order: ByteOrder) -> Self {
        info!("Using http light client with endpoint {}", url);
        self.with(
            HttpLightClient::new(url.as_str())
                .with_byte_order(byte_order)
                .with_slow_backoff(),
        )
    }

    pub fn tcp_lights(self, url: &Url, byte_order: ByteOrder) -> Self {
        info!("Using tcp light client with endpoint {}", url);
        self.with(
            TcpLightClient::new(url.as_str())
                .with_byte_order(byte_order)
                .with_default_backoff(),
        )
    }

    pub fn udp_lights(self, url: &Url, byte_order: ByteOrder) -> Self {
        info!("Using udp light client with endpoint {}", url);
        self.with(
            UdpLightClient::new(url.as_str())
                .with_byte_order(byte_order)
                .with_default_backoff(),
        )
    }

    pub fn local_lights(self, byte_order: ByteOrder) -> Result<Self, Box<dyn Error>> {
        info!("Using tty lights client with autodetected port");
        Ok(self.tty_lights(TtyLightClient::detect()?, byte_order))
    }

    pub fn local_lights_at(
        self,
        path: &Path,
        byte_order: ByteOrder,
    ) -> Result<Self, Box<dyn Error>> {
        info!("Using tty lights client with port {}", path.display());
        Ok(self.tty_lights(TtyLightClient::from_path(path)?, byte_order))
    }

    fn tty_lights(self, client: TtyLightClient, byte_order: ByteOrder) -> Self {
        self.with(client.with_byte_order(byte_order).with_default_backoff())
    }

    /// Builds a client. A single endpoint without observers is returned as is.
    pub fn build(mut self) -> BoxedClient {
        if self.observers.is_empty() && self.endpoints.len() == 1 {
            self.endpoints.remove(0)
        } else {
            Box::new(self.build_combined())
        }
    }

    /// Builds a `CombinedLightClient`, whatever the number of clients.
    pub fn build_combined(self) -> CombinedLightClient {
        CombinedLightClient {
            endpoints: self.endpoints,
            observers: self.observers,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backoff_decorator::{BackoffConfig, BackoffDecorator};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn missing_serial_port_is_an_error() {
        let config = LightsConfig {
            endpoint: LightsEndpoint::Tty(TtyLightsConfig::Path("/nonexistent/tty".into())),
            byte_order: ByteOrder::Rgb,
        };

        let error = CombinedLightClient::builder()
            .with_config(&[config])
            .err()
            .expect("opening a missing port to fail");

        assert!(error.to_string().contains("/nonexistent/tty"), "{error}");
    }

    /// Test client that answers with a fixed result and counts the frames it received.
    struct FakeClient {
        result: Result<(), LightClientError>,
        frames: Arc<AtomicUsize>,
    }

    impl FakeClient {
        fn new(result: Result<(), LightClientError>) -> (Self, Arc<AtomicUsize>) {
            let frames = Arc::new(AtomicUsize::new(0));
            (
                Self {
                    result,
                    frames: frames.clone(),
                },
                frames,
            )
        }
    }

    #[async_trait]
    impl LightClient for FakeClient {
        async fn display_frame(&self, _frame: &lightfx::Frame) -> Result<(), LightClientError> {
            self.frames.fetch_add(1, Ordering::SeqCst);
            self.result.clone()
        }
    }

    fn lost(reason: &str) -> Result<(), LightClientError> {
        Err(LightClientError::ConnectionLost {
            reason: reason.into(),
        })
    }

    fn frame() -> lightfx::Frame {
        lightfx::Frame::new(3, lightfx::Color::white())
    }

    fn count(frames: &Arc<AtomicUsize>) -> usize {
        frames.load(Ordering::SeqCst)
    }

    #[tokio::test]
    async fn no_clients_keeps_process_exited_and_strict_send_is_ok() {
        let combined = CombinedLightClient::builder().build_combined();
        assert_eq!(combined.endpoint_count(), 0);
        assert_eq!(
            combined.display_frame(&frame()).await,
            Err(LightClientError::ProcessExited)
        );
        assert_eq!(combined.display_frame_on_all(&frame()).await, Ok(()));
    }

    #[tokio::test]
    async fn zero_endpoints_observer_still_receives_frame() {
        let (observer, frames) = FakeClient::new(Ok(()));
        let combined = CombinedLightClient::builder()
            .with_observer(observer)
            .build_combined();

        assert_eq!(combined.endpoint_count(), 0);
        assert_eq!(combined.display_frame_on_all(&frame()).await, Ok(()));
        assert_eq!(count(&frames), 1);
    }

    #[tokio::test]
    async fn one_endpoint_ok() {
        let (endpoint, frames) = FakeClient::new(Ok(()));
        let combined = CombinedLightClient::builder()
            .with(endpoint)
            .build_combined();

        assert_eq!(combined.endpoint_count(), 1);
        assert_eq!(combined.display_frame_on_all(&frame()).await, Ok(()));
        assert_eq!(combined.display_frame(&frame()).await, Ok(()));
        assert_eq!(count(&frames), 2);
    }

    #[tokio::test]
    async fn one_endpoint_failing_is_an_error_for_both_sends() {
        let (endpoint, _) = FakeClient::new(lost("cable"));
        let combined = CombinedLightClient::builder()
            .with(endpoint)
            .build_combined();

        let strict = combined.display_frame_on_all(&frame()).await;
        assert!(
            matches!(&strict, Err(LightClientError::ConnectionLost { reason }) if reason.contains("cable")),
            "{strict:?}"
        );
        assert!(matches!(
            combined.display_frame(&frame()).await,
            Err(LightClientError::ConnectionLost { .. })
        ));
    }

    #[tokio::test]
    async fn two_endpoints_one_failing_strict_errors_but_plain_succeeds() {
        let (good, good_frames) = FakeClient::new(Ok(()));
        let (bad, bad_frames) = FakeClient::new(lost("unplugged"));
        let combined = CombinedLightClient::builder()
            .with(good)
            .with(bad)
            .build_combined();

        let strict = combined.display_frame_on_all(&frame()).await;
        match strict {
            Err(LightClientError::ConnectionLost { reason }) => {
                assert!(reason.contains("endpoint 2"), "{reason}");
                assert!(reason.contains("unplugged"), "{reason}");
                assert!(!reason.contains("endpoint 1"), "{reason}");
            }
            other => panic!("expected ConnectionLost, got {other:?}"),
        }
        assert_eq!(combined.display_frame(&frame()).await, Ok(()));
        // Both endpoints are attempted by each send.
        assert_eq!(count(&good_frames), 2);
        assert_eq!(count(&bad_frames), 2);
    }

    #[tokio::test]
    async fn two_endpoints_all_failing() {
        let (first, _) = FakeClient::new(lost("first"));
        let (second, _) = FakeClient::new(lost("second"));
        let combined = CombinedLightClient::builder()
            .with(first)
            .with(second)
            .build_combined();

        assert!(matches!(
            combined.display_frame_on_all(&frame()).await,
            Err(LightClientError::ConnectionLost { reason })
                if reason.contains("first") && reason.contains("second")
        ));
        assert!(matches!(
            combined.display_frame(&frame()).await,
            Err(LightClientError::ConnectionLost { .. })
        ));
    }

    #[tokio::test]
    async fn all_endpoints_process_exited_keeps_process_exited() {
        let (first, _) = FakeClient::new(Err(LightClientError::ProcessExited));
        let (second, _) = FakeClient::new(Err(LightClientError::ProcessExited));
        let combined = CombinedLightClient::builder()
            .with(first)
            .with(second)
            .build_combined();

        assert_eq!(
            combined.display_frame(&frame()).await,
            Err(LightClientError::ProcessExited)
        );
        assert!(matches!(
            combined.display_frame_on_all(&frame()).await,
            Err(LightClientError::ConnectionLost { .. })
        ));
    }

    #[tokio::test]
    async fn failing_observer_does_not_affect_strict_send() {
        let (endpoint, _) = FakeClient::new(Ok(()));
        let (observer, observer_frames) = FakeClient::new(lost("feedback closed"));
        let combined = CombinedLightClient::builder()
            .with(endpoint)
            .with_observer(observer)
            .build_combined();

        assert_eq!(combined.display_frame_on_all(&frame()).await, Ok(()));
        assert_eq!(count(&observer_frames), 1);
    }

    #[tokio::test]
    async fn process_exited_observer_does_not_affect_strict_send() {
        let (endpoint, _) = FakeClient::new(Ok(()));
        let (observer, _) = FakeClient::new(Err(LightClientError::ProcessExited));
        let combined = CombinedLightClient::builder()
            .with(endpoint)
            .with_observer(observer)
            .build_combined();

        assert_eq!(combined.display_frame_on_all(&frame()).await, Ok(()));
        assert_eq!(combined.display_frame(&frame()).await, Ok(()));
    }

    #[tokio::test]
    async fn observer_success_counts_for_plain_send_only() {
        let (endpoint, _) = FakeClient::new(lost("cable"));
        let (observer, _) = FakeClient::new(Ok(()));
        let combined = CombinedLightClient::builder()
            .with(endpoint)
            .with_observer(observer)
            .build_combined();

        assert_eq!(combined.display_frame(&frame()).await, Ok(()));
        assert!(combined.display_frame_on_all(&frame()).await.is_err());
    }

    #[tokio::test]
    async fn all_processexited_including_observer_keeps_process_exited() {
        let (endpoint, _) = FakeClient::new(Err(LightClientError::ProcessExited));
        let (observer, _) = FakeClient::new(Err(LightClientError::ProcessExited));
        let combined = CombinedLightClient::builder()
            .with(endpoint)
            .with_observer(observer)
            .build_combined();

        assert_eq!(
            combined.display_frame(&frame()).await,
            Err(LightClientError::ProcessExited)
        );
    }

    fn report(
        result: Result<(), LightClientError>,
        all_endpoints_accepted: bool,
    ) -> PlaybackReport {
        PlaybackReport {
            result,
            all_endpoints_accepted,
        }
    }

    #[tokio::test]
    async fn playback_report_without_endpoints_has_all_of_them_accept() {
        let nothing = CombinedLightClient::builder().build_combined();
        assert_eq!(
            nothing.display_frame_for_playback(&frame()).await,
            report(Err(LightClientError::ProcessExited), true)
        );

        for observer_result in [Ok(()), lost("feedback closed")] {
            let (observer, frames) = FakeClient::new(observer_result);
            let combined = CombinedLightClient::builder()
                .with_observer(observer)
                .build_combined();

            let sent = combined.display_frame_for_playback(&frame()).await;

            assert!(sent.all_endpoints_accepted);
            assert_eq!(sent.result, combined.display_frame(&frame()).await);
            assert_eq!(count(&frames), 2);
        }
    }

    #[tokio::test]
    async fn playback_report_looks_at_endpoints_only() {
        for (first, second, observer, expected) in [
            (Ok(()), Ok(()), lost("feedback"), true),
            (Ok(()), lost("unplugged"), Ok(()), false),
            (lost("cable"), lost("unplugged"), Ok(()), false),
            (lost("cable"), lost("unplugged"), lost("feedback"), false),
            (
                Err(LightClientError::ProcessExited),
                Err(LightClientError::ProcessExited),
                Err(LightClientError::ProcessExited),
                false,
            ),
        ] {
            let (first, first_frames) = FakeClient::new(first);
            let (second, second_frames) = FakeClient::new(second);
            let (observer, observer_frames) = FakeClient::new(observer);
            let combined = CombinedLightClient::builder()
                .with(first)
                .with(second)
                .with_observer(observer)
                .build_combined();

            let sent = combined.display_frame_for_playback(&frame()).await;

            assert_eq!(sent.all_endpoints_accepted, expected, "{sent:?}");
            assert_eq!(sent.result, combined.display_frame(&frame()).await);
            for frames in [first_frames, second_frames, observer_frames] {
                assert_eq!(count(&frames), 2);
            }
        }
    }

    #[tokio::test]
    async fn only_the_strict_send_tries_an_endpoint_which_is_waiting_to_reconnect() {
        let (endpoint, endpoint_frames) = FakeClient::new(lost("cable"));
        let endpoint = BackoffDecorator::new(
            endpoint,
            BackoffConfig {
                start_delay: chrono::Duration::hours(1),
                max_delay: chrono::Duration::hours(1),
            },
        );
        let (observer, observer_frames) = FakeClient::new(Ok(()));
        let combined = CombinedLightClient::builder()
            .with(endpoint)
            .with_observer(observer)
            .build_combined();

        // The first failure starts the waiting.
        assert_eq!(
            combined.display_frame_for_playback(&frame()).await,
            report(Ok(()), false)
        );
        assert_eq!(
            combined.display_frame_for_playback(&frame()).await,
            report(Ok(()), false)
        );
        assert_eq!(combined.display_frame(&frame()).await, Ok(()));
        assert_eq!(count(&endpoint_frames), 1);

        for _ in 0..3 {
            let strict = combined.display_frame_on_all(&frame()).await;
            assert!(
                matches!(&strict, Err(LightClientError::ConnectionLost { reason }) if reason.contains("cable")),
                "{strict:?}"
            );
        }
        assert_eq!(count(&endpoint_frames), 4);
        assert_eq!(count(&observer_frames), 6);
    }

    #[tokio::test]
    async fn build_with_one_endpoint_and_observer_reaches_both() {
        let (endpoint, endpoint_frames) = FakeClient::new(Ok(()));
        let (observer, observer_frames) = FakeClient::new(Ok(()));
        let client = CombinedLightClient::builder()
            .with(endpoint)
            .with_observer(observer)
            .build();

        assert_eq!(client.display_frame(&frame()).await, Ok(()));
        assert_eq!(count(&endpoint_frames), 1);
        assert_eq!(count(&observer_frames), 1);
    }

    #[tokio::test]
    async fn build_with_one_endpoint_returns_it_directly() {
        let (endpoint, frames) = FakeClient::new(lost("cable"));
        let client = CombinedLightClient::builder().with(endpoint).build();

        assert!(matches!(
            client.display_frame(&frame()).await,
            Err(LightClientError::ConnectionLost { .. })
        ));
        assert_eq!(count(&frames), 1);
    }
}
