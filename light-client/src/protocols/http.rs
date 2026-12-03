use crate::LightClientError;
use async_trait::async_trait;
use bytes::Bytes;
use log::debug;
use reqwest::{StatusCode, header::CONNECTION, redirect};
use std::time::Duration;

use super::ProtocolLightClient;

#[derive(Clone)]
pub struct HttpLightClient {
    url: String,
    http_client: reqwest::Client,
}

impl HttpLightClient {
    pub fn new(url: &str) -> Self {
        Self {
            url: url.to_owned(),
            http_client: reqwest::Client::builder()
                .http1_title_case_headers()
                .tcp_keepalive(Duration::from_secs(10))
                .timeout(Duration::from_secs(1))
                .redirect(redirect::Policy::custom(follow_if_frame_is_kept))
                .build()
                .unwrap(),
        }
    }
}

/// Follows only the redirects which repeat the request as it is. The others turn it into a GET
/// without the frame, whose success would mean nothing, so they are returned as the answer.
fn follow_if_frame_is_kept(attempt: redirect::Attempt) -> redirect::Action {
    match attempt.status() {
        StatusCode::TEMPORARY_REDIRECT | StatusCode::PERMANENT_REDIRECT => {
            // Limits the length of redirect chains.
            redirect::Policy::default().redirect(attempt)
        }
        _ => attempt.stop(),
    }
}

#[async_trait]
impl ProtocolLightClient for HttpLightClient {
    async fn display_frame(&self, pixels: Bytes) -> Result<(), LightClientError> {
        match self
            .http_client
            .post(&self.url)
            .header(CONNECTION, "keep-alive")
            .body(pixels)
            .send()
            .await
        {
            Ok(response) if response.status().is_success() => Ok(()),
            Ok(response) => {
                let status = response.status();
                debug!("Light endpoint rejected frame with HTTP status {}", status);
                Err(LightClientError::ConnectionLost {
                    reason: format!("HTTP status {status}"),
                })
            }
            Err(err) => {
                debug!("Failed to send frame to light client: {}", err);
                Err(LightClientError::ConnectionLost {
                    reason: err.to_string(),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LightClient, config::ByteOrder};
    use lightfx::{Color, Frame};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
        sync::{mpsc, oneshot},
    };

    /// Accepts one connection on an ephemeral 127.0.0.1 port, answers with `status_line` and
    /// reports the request body it received.
    async fn mock_server(status_line: &'static str) -> (String, oneshot::Receiver<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/lights", listener.local_addr().unwrap());
        let (body_sender, body_receiver) = oneshot::channel();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let body = read_request_body(&mut socket).await;
            let response =
                format!("{status_line}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.shutdown().await.ok();
            let _ = body_sender.send(body);
        });
        (url, body_receiver)
    }

    async fn read_request_body(socket: &mut TcpStream) -> Vec<u8> {
        read_request(socket).await.1
    }

    /// Returns the request line and the body.
    async fn read_request(socket: &mut TcpStream) -> (String, Vec<u8>) {
        let mut buf = Vec::new();
        let header_end = loop {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
            read_more(socket, &mut buf).await;
        };
        let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
        let request_line = head.lines().next().unwrap().to_owned();
        let headers = head.to_ascii_lowercase();
        let length: usize = headers
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .map(|value| value.trim().parse().unwrap())
            .unwrap_or(0);
        while buf.len() < header_end + length {
            read_more(socket, &mut buf).await;
        }
        (request_line, buf[header_end..header_end + length].to_vec())
    }

    async fn read_more(socket: &mut TcpStream, buf: &mut Vec<u8>) {
        let mut chunk = [0u8; 1024];
        let n = socket.read(&mut chunk).await.unwrap();
        assert!(
            n > 0,
            "client closed the connection before sending the full request"
        );
        buf.extend_from_slice(&chunk[..n]);
    }

    fn two_pixel_frame() -> Frame {
        Frame::from_vec(vec![Color::rgb(255, 128, 0), Color::rgb(0, 0, 0)])
    }

    #[tokio::test]
    async fn success_status_is_ok_and_frame_bytes_are_converted() {
        let (url, body) = mock_server("HTTP/1.1 200 OK").await;
        let client = HttpLightClient::new(&url).with_byte_order(ByteOrder::Grb);

        let result = client.display_frame(&two_pixel_frame()).await;

        assert_eq!(result, Ok(()));
        // GRB order, then gamma: 128 -> 128*128/255 = 64.25 -> 64. Black stays black.
        assert_eq!(body.await.unwrap(), vec![64, 255, 0, 0, 0, 0]);
    }

    #[tokio::test]
    async fn server_error_status_is_connection_lost() {
        let (url, body) = mock_server("HTTP/1.1 500 Internal Server Error").await;
        let client = HttpLightClient::new(&url).with_byte_order(ByteOrder::Rgb);

        let result = client.display_frame(&two_pixel_frame()).await;

        assert!(
            matches!(&result, Err(LightClientError::ConnectionLost { reason }) if reason.contains("500")),
            "{result:?}"
        );
        assert_eq!(body.await.unwrap(), vec![255, 64, 0, 0, 0, 0]);
    }

    #[tokio::test]
    async fn not_found_status_is_connection_lost() {
        let (url, _body) = mock_server("HTTP/1.1 404 Not Found").await;
        let client = HttpLightClient::new(&url).with_byte_order(ByteOrder::Rgb);

        let result = client.display_frame(&two_pixel_frame()).await;

        assert!(
            matches!(&result, Err(LightClientError::ConnectionLost { reason }) if reason.contains("404")),
            "{result:?}"
        );
    }

    /// Answers every request on an ephemeral 127.0.0.1 port: those for `/lights` with
    /// `status_line` and a redirect to `location`, others with 200. Reports the method, path and
    /// body of each request.
    async fn redirecting_server(
        status_line: &'static str,
        location: &'static str,
    ) -> (String, mpsc::UnboundedReceiver<(String, Vec<u8>)>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/lights", listener.local_addr().unwrap());
        let (sender, requests) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let (request_line, body) = read_request(&mut socket).await;
                let request = request_line.trim_end_matches(" HTTP/1.1").to_owned();
                let answer = if request.ends_with(" /lights") {
                    format!("{status_line}\r\nLocation: {location}")
                } else {
                    "HTTP/1.1 200 OK".to_owned()
                };
                // Before answering, so that it is there when the client has the answer.
                let _ = sender.send((request, body));
                let response =
                    format!("{answer}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                socket.write_all(response.as_bytes()).await.unwrap();
                socket.shutdown().await.ok();
            }
        });
        (url, requests)
    }

    fn received(
        requests: &mut mpsc::UnboundedReceiver<(String, Vec<u8>)>,
    ) -> Vec<(String, Vec<u8>)> {
        std::iter::from_fn(|| requests.try_recv().ok()).collect()
    }

    #[tokio::test]
    async fn redirects_which_keep_the_frame_are_followed() {
        for status_line in [
            "HTTP/1.1 307 Temporary Redirect",
            "HTTP/1.1 308 Permanent Redirect",
        ] {
            let (url, mut requests) = redirecting_server(status_line, "/moved").await;
            let client = HttpLightClient::new(&url).with_byte_order(ByteOrder::Rgb);

            let result = client.display_frame(&two_pixel_frame()).await;

            assert_eq!(result, Ok(()), "{status_line}");
            let frame = vec![255, 64, 0, 0, 0, 0];
            assert_eq!(
                received(&mut requests),
                [
                    ("POST /lights".to_owned(), frame.clone()),
                    ("POST /moved".to_owned(), frame),
                ],
                "{status_line}"
            );
        }
    }

    #[tokio::test]
    async fn redirects_which_drop_the_frame_are_connection_lost() {
        for (status_line, code) in [
            ("HTTP/1.1 301 Moved Permanently", "301"),
            ("HTTP/1.1 302 Found", "302"),
            ("HTTP/1.1 303 See Other", "303"),
        ] {
            let (url, mut requests) = redirecting_server(status_line, "/moved").await;
            let client = HttpLightClient::new(&url).with_byte_order(ByteOrder::Rgb);

            let result = client.display_frame(&two_pixel_frame()).await;

            assert!(
                matches!(&result, Err(LightClientError::ConnectionLost { reason }) if reason.contains(code)),
                "{result:?}"
            );
            assert_eq!(received(&mut requests).len(), 1, "{status_line}");
        }
    }

    #[tokio::test]
    async fn a_redirect_loop_is_connection_lost() {
        let (url, mut requests) =
            redirecting_server("HTTP/1.1 307 Temporary Redirect", "/lights").await;
        let client = HttpLightClient::new(&url).with_byte_order(ByteOrder::Rgb);

        let result = client.display_frame(&two_pixel_frame()).await;

        assert!(
            matches!(result, Err(LightClientError::ConnectionLost { .. })),
            "{result:?}"
        );
        assert!(received(&mut requests).len() <= 11);
    }

    #[tokio::test]
    async fn nothing_listening_is_connection_lost() {
        // Bind to get a free port, then close the listener so nothing answers there.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/lights", listener.local_addr().unwrap());
        drop(listener);
        let client = HttpLightClient::new(&url).with_byte_order(ByteOrder::Rgb);

        let result = client.display_frame(&two_pixel_frame()).await;

        assert!(
            matches!(result, Err(LightClientError::ConnectionLost { .. })),
            "{result:?}"
        );
    }
}
