use crate::LightClientError;
use async_trait::async_trait;
use bytes::{Buf, Bytes};
use futures_util::TryFutureExt;
use log::{debug, error, info};
use std::{
    io::{Cursor, ErrorKind},
    sync::Arc,
    time::Duration,
};
use tokio::{io::AsyncWriteExt, net::TcpStream, sync::Mutex};

use super::ProtocolLightClient;

/// Most reads spent on discarding incoming data before a frame is sent.
const MAX_DISCARDING_READS: usize = 16;

/// Sends frames over a TCP connection which is kept open, and reconnects when needed.
///
/// `Ok` only means that the frame was handed to the operating system. A connection which the
/// peer has closed or reset is noticed before sending, but a peer which hangs or has vanished
/// without closing it (for example after losing power) cannot be detected.
#[derive(Clone)]
pub struct TcpLightClient {
    url: String,
    stream: Arc<Mutex<Option<TcpStream>>>,
    timeout: Duration,
}

impl TcpLightClient {
    pub fn new(url: &str) -> Self {
        let url = url.strip_prefix("tcp://").unwrap_or(url);
        Self {
            url: url.to_owned(),
            stream: Arc::new(Mutex::new(None)),
            timeout: Duration::from_secs(1),
        }
    }

    async fn connect(&self) -> Result<TcpStream, LightClientError> {
        debug!("Connecting to remote lights via TCP");
        let connect = TcpStream::connect(&self.url).and_then(|s| async {
            s.set_nodelay(true)?;
            Ok(s)
        });
        match tokio::time::timeout(self.timeout, connect).await {
            Ok(Ok(stream)) => {
                info!("Successfully connected to TCP lights");
                Ok(stream)
            }
            Ok(Err(e)) => Err(LightClientError::ConnectionLost {
                reason: e.to_string(),
            }),
            Err(_) => Err(LightClientError::ConnectionLost {
                reason: "Timeout".into(),
            }),
        }
    }
}

/// Whether the peer has closed or reset the connection, as far as is known without waiting.
///
/// The lights aren't expected to send anything, so incoming data is discarded.
fn closed_by_peer(stream: &TcpStream) -> bool {
    let mut discarded = [0; 1024];
    for _ in 0..MAX_DISCARDING_READS {
        match stream.try_read(&mut discarded) {
            Ok(0) => return true,
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::WouldBlock => return false,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return true,
        }
    }
    false
}

#[async_trait]
impl ProtocolLightClient for TcpLightClient {
    async fn display_frame(&self, pixels: Bytes) -> Result<(), LightClientError> {
        let mut stream = self.stream.lock().await;

        // Writing to such a connection would appear to succeed, and the frame would be lost.
        if stream.as_ref().is_some_and(closed_by_peer) {
            info!("TCP lights closed the connection, reconnecting");
            *stream = None;
        }

        let res = {
            let stream = if let Some(ref mut stream) = *stream {
                stream
            } else {
                *stream = Some(self.connect().await?);
                stream.as_mut().unwrap()
            };
            let mut buf =
                Cursor::new([(pixels.len() as u16).to_le_bytes().as_ref(), &pixels].concat());
            let result = tokio::time::timeout(self.timeout, stream.write_all_buf(&mut buf)).await;
            if buf.remaining() != 0 && buf.remaining() != buf.get_ref().len() {
                error!(
                    "Write failed, {} out of {} bytes were not written",
                    buf.remaining(),
                    buf.get_ref().len()
                );
            }
            result
        };

        match res {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(e)) => {
                *stream = None;
                Err(LightClientError::ConnectionLost {
                    reason: e.to_string(),
                })
            }
            Err(_) => {
                *stream = None;
                Err(LightClientError::ConnectionLost {
                    reason: "Timeout".into(),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, Interest},
        net::TcpListener,
        time::timeout,
    };

    /// Only so that a broken client fails the test instead of hanging it.
    const PATIENCE: Duration = Duration::from_secs(10);

    async fn lights() -> (TcpListener, TcpLightClient) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("tcp://{}", listener.local_addr().unwrap());
        (listener, TcpLightClient::new(&url))
    }

    async fn send(client: &TcpLightClient, pixels: &'static [u8]) -> Result<(), LightClientError> {
        client.display_frame(Bytes::from_static(pixels)).await
    }

    async fn accept(listener: &TcpListener) -> TcpStream {
        timeout(PATIENCE, listener.accept())
            .await
            .expect("a new connection")
            .unwrap()
            .0
    }

    async fn expect_frame(connection: &mut TcpStream, pixels: &[u8]) {
        let mut frame = vec![0; 2 + pixels.len()];
        timeout(PATIENCE, connection.read_exact(&mut frame))
            .await
            .expect("a frame")
            .unwrap();
        assert_eq!(frame[..2], (pixels.len() as u16).to_le_bytes());
        assert_eq!(&frame[2..], pixels);
    }

    /// Waits until the client's side has heard that the peer closed the connection.
    async fn until_closure_arrives(client: &TcpLightClient) {
        let stream = client.stream.lock().await;
        let stream = stream.as_ref().expect("a connection");
        timeout(PATIENCE, async {
            while !stream
                .ready(Interest::READABLE)
                .await
                .unwrap()
                .is_read_closed()
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the closure");
    }

    #[tokio::test]
    async fn frame_after_the_peer_closed_goes_over_a_new_connection() {
        let (listener, client) = lights().await;
        assert_eq!(send(&client, &[1, 2, 3]).await, Ok(()));
        let mut first = accept(&listener).await;
        expect_frame(&mut first, &[1, 2, 3]).await;
        drop(first);
        until_closure_arrives(&client).await;

        assert_eq!(send(&client, &[4, 5, 6]).await, Ok(()));

        let mut second = accept(&listener).await;
        expect_frame(&mut second, &[4, 5, 6]).await;
    }

    #[tokio::test]
    async fn frame_after_the_peer_reset_goes_over_a_new_connection() {
        let (listener, client) = lights().await;
        assert_eq!(send(&client, &[1, 2, 3]).await, Ok(()));
        let first = accept(&listener).await;
        // Closing with unread data resets the connection.
        first.readable().await.unwrap();
        drop(first);
        until_closure_arrives(&client).await;

        assert_eq!(send(&client, &[4, 5, 6]).await, Ok(()));

        let mut second = accept(&listener).await;
        expect_frame(&mut second, &[4, 5, 6]).await;
    }

    #[tokio::test]
    async fn frame_is_not_confirmed_if_the_peer_closed_and_is_gone() {
        let (listener, client) = lights().await;
        assert_eq!(send(&client, &[1, 2, 3]).await, Ok(()));
        let mut first = accept(&listener).await;
        expect_frame(&mut first, &[1, 2, 3]).await;
        drop(first);
        drop(listener);
        until_closure_arrives(&client).await;

        let result = send(&client, &[4, 5, 6]).await;

        assert!(
            matches!(result, Err(LightClientError::ConnectionLost { .. })),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn unexpected_data_is_discarded_and_the_connection_kept() {
        // Less and more than is discarded before one frame.
        for length in [10, 40 * 1024] {
            let (listener, client) = lights().await;
            assert_eq!(send(&client, &[1, 2, 3]).await, Ok(()));
            let mut connection = accept(&listener).await;
            expect_frame(&mut connection, &[1, 2, 3]).await;
            connection.write_all(&vec![7; length]).await.unwrap();
            client
                .stream
                .lock()
                .await
                .as_ref()
                .unwrap()
                .readable()
                .await
                .unwrap();

            assert_eq!(send(&client, &[4, 5, 6]).await, Ok(()));

            // Fails if the client has replaced the connection.
            expect_frame(&mut connection, &[4, 5, 6]).await;
        }
    }

    #[tokio::test]
    async fn closure_behind_unexpected_data_is_noticed() {
        let (listener, client) = lights().await;
        assert_eq!(send(&client, &[1, 2, 3]).await, Ok(()));
        let mut first = accept(&listener).await;
        expect_frame(&mut first, &[1, 2, 3]).await;
        first.write_all(&[7; 3000]).await.unwrap();
        drop(first);
        until_closure_arrives(&client).await;

        assert_eq!(send(&client, &[4, 5, 6]).await, Ok(()));

        let mut second = accept(&listener).await;
        expect_frame(&mut second, &[4, 5, 6]).await;
    }
}
