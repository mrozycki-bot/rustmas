use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};
use webapi_model::capture::{CaptureKind, CaptureStep};

use super::*;

struct Received {
    request_line: String,
    headers: String,
    body: Vec<u8>,
}

/// Answers every request on an ephemeral 127.0.0.1 port with `response`, which lacks the headers
/// about length and connection, and reports what it received.
async fn server(
    status: &'static str,
    content_type: &'static str,
    body: &'static str,
) -> (Url, mpsc::UnboundedReceiver<Received>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let (sender, receiver) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            let mut chunk = [0u8; 1024];
            let (head, start, length) = loop {
                if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..end]).to_ascii_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .map(|value| value.trim().parse().unwrap())
                        .unwrap_or(0);
                    break (head, end + 4, length);
                }
                let n = socket.read(&mut chunk).await.unwrap();
                assert!(n > 0);
                data.extend_from_slice(&chunk[..n]);
            };
            while data.len() < start + length {
                let n = socket.read(&mut chunk).await.unwrap();
                assert!(n > 0);
                data.extend_from_slice(&chunk[..n]);
            }
            let _ = sender.send(Received {
                request_line: String::from_utf8_lossy(&data)
                    .lines()
                    .next()
                    .unwrap()
                    .to_owned(),
                headers: head,
                body: data[start..start + length].to_vec(),
            });
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.shutdown().await.ok();
        }
    });
    (url, receiver)
}

const STEP: &str =
    r#"{"attempt":3,"step":{"type":"reference"},"lights_ready":false,"light_error":"gone"}"#;

#[tokio::test]
async fn an_upload_sends_the_picture_as_it_is() {
    let (url, mut requests) = server("200 OK", "application/json", STEP).await;
    let client = CaptureClient::new(url).unwrap();

    let response = client
        .upload_light(
            "20261204-1",
            CaptureView::Back,
            7,
            CapturePicture::On,
            None,
            vec![1, 2, 3, 0, 255],
        )
        .await
        .unwrap();

    assert_eq!(response.attempt, 3);
    assert_eq!(response.step, CaptureStep::Reference);
    assert!(!response.lights_ready);
    assert_eq!(response.light_error.as_deref(), Some("gone"));
    let request = requests.recv().await.unwrap();
    assert_eq!(
        request.request_line,
        "POST /capture/sessions/20261204-1/views/back/lights/7/on/ HTTP/1.1"
    );
    assert!(request.headers.contains("content-length: 5"));
    assert_eq!(request.body, [1, 2, 3, 0, 255]);
}

#[tokio::test]
async fn changes_of_an_attempt_name_it() {
    let (url, mut requests) = server("200 OK", "application/json", STEP).await;
    let client = CaptureClient::new(url).unwrap();
    let view = CaptureView::Left;

    client
        .upload_light("1", view, 2, CapturePicture::Off, Some(3), vec![7])
        .await
        .unwrap();
    client.skip_light("1", view, 2, Some(3)).await.unwrap();
    client.skip_light("1", view, 2, None).await.unwrap();
    client.retake_light("1", view, 2, Some(3)).await.unwrap();
    client.retake_light("1", view, 2, None).await.unwrap();
    client
        .upload_reference("1", view, Some(3), vec![8])
        .await
        .unwrap();
    client
        .upload_reference("1", view, None, vec![8])
        .await
        .unwrap();

    for expected in [
        "lights/2/off/?attempt=3",
        "lights/2/skip/?attempt=3",
        "lights/2/skip/",
        "lights/2/retake/?attempt=3",
        "lights/2/retake/",
        "reference/?attempt=3",
        "reference/",
    ] {
        assert_eq!(
            requests.recv().await.unwrap().request_line,
            format!("POST /capture/sessions/1/views/left/{expected} HTTP/1.1")
        );
    }
}

#[tokio::test]
async fn the_address_of_the_server_can_have_a_path() {
    for suffix in ["/api", "/api/"] {
        let (url, mut requests) = server("200 OK", "application/json", "null").await;
        let client = CaptureClient::new(url.join(suffix).unwrap()).unwrap();

        client.release_session("1").await.unwrap();

        assert_eq!(
            requests.recv().await.unwrap().request_line,
            "POST /api/capture/sessions/1/release/ HTTP/1.1"
        );
    }
}

#[tokio::test]
async fn posts_without_content_give_their_length() {
    let (url, mut requests) = server("200 OK", "application/json", "null").await;
    let client = CaptureClient::new(url).unwrap();
    let view = CaptureView::Back;

    // The answer fits only some of these, which doesn't matter here.
    client.activate_session("1").await.ok();
    client.release_session("1").await.ok();
    client.delete_session("1").await.ok();
    client.aim("1", view).await.ok();
    client.start_view("1", view).await.ok();
    client.sync_view("1", view).await.ok();
    client.skip_light("1", view, 2, None).await.ok();
    client.skip_light("1", view, 2, Some(3)).await.ok();
    client.retake_light("1", view, 2, None).await.ok();
    client.retake_light("1", view, 2, Some(3)).await.ok();
    client.apply_session("1").await.ok();

    for expected in [
        "activate/",
        "release/",
        "delete/",
        "views/back/aim/",
        "views/back/start/",
        "views/back/sync/",
        "views/back/lights/2/skip/",
        "views/back/lights/2/skip/?attempt=3",
        "views/back/lights/2/retake/",
        "views/back/lights/2/retake/?attempt=3",
        "apply/",
    ] {
        let request = requests.recv().await.unwrap();
        assert_eq!(
            request.request_line,
            format!("POST /capture/sessions/1/{expected} HTTP/1.1")
        );
        let lengths: Vec<&str> = request
            .headers
            .lines()
            .filter(|line| line.starts_with("content-length:"))
            .collect();
        assert_eq!(lengths, ["content-length: 0"], "{expected}");
        assert!(request.body.is_empty());
    }
}

#[tokio::test]
async fn requests_with_json_say_so() {
    let (url, mut requests) =
        server("409 Conflict", "application/json", r#"{"error":"busy"}"#).await;
    let client = CaptureClient::new(url).unwrap();

    let error = client
        .create_session(&CreateCaptureSessionRequest {
            kind: CaptureKind::TwoD,
            light_count: 3,
            debug_images: true,
        })
        .await
        .unwrap_err();

    assert_eq!(
        error,
        CaptureClientError::Api {
            status: 409,
            message: "busy".into()
        }
    );
    let request = requests.recv().await.unwrap();
    assert_eq!(request.request_line, "POST /capture/sessions/ HTTP/1.1");
    assert!(request.headers.contains("content-type: application/json"));
    assert_eq!(
        String::from_utf8(request.body).unwrap(),
        r#"{"kind":"2d","light_count":3,"debug_images":true}"#
    );
}

#[tokio::test]
async fn answers_from_something_else_are_told_apart() {
    for (status, code) in [
        ("502 Bad Gateway", 502),
        ("413 Payload Too Large", 413),
        ("200 OK", 200),
        ("301 Moved Permanently", 301),
    ] {
        let (url, _requests) = server(status, "text/html", "<html>proxy</html>").await;
        let client = CaptureClient::new(url).unwrap();

        let error = client.session_status("1").await.unwrap_err();
        assert!(
            matches!(&error, CaptureClientError::Unexpected { status, .. } if *status == code),
            "{error:?}"
        );
        let error = client.result_csv("1").await.unwrap_err();
        assert!(
            matches!(&error, CaptureClientError::Unexpected { status, .. } if *status == code),
            "{error:?}"
        );
    }
}

#[tokio::test]
async fn a_csv_file_is_returned_as_it_is() {
    let (url, _requests) = server("200 OK", "text/csv; charset=utf-8", "1.0,2.0,3.0\n").await;
    let client = CaptureClient::new(url).unwrap();

    assert_eq!(client.result_csv("1").await.unwrap(), b"1.0,2.0,3.0\n");
}

#[tokio::test]
async fn nothing_listening_gives_no_answer() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    drop(listener);
    let client = CaptureClient::new(url).unwrap();

    let error = client.session_status("1").await.unwrap_err();

    assert!(
        matches!(error, CaptureClientError::NoAnswer(_)),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_server_which_stays_silent_times_out() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let client = CaptureClient::with_timeouts(
        url,
        CaptureTimeouts {
            request: Duration::from_millis(100),
            ..CaptureTimeouts::default()
        },
    )
    .unwrap();

    let error = client.session_status("1").await.unwrap_err();

    assert!(
        matches!(error, CaptureClientError::NoAnswer(_)),
        "{error:?}"
    );
    drop(listener);
}

#[tokio::test]
async fn a_session_id_cannot_address_anything_else() {
    let client = CaptureClient::new(Url::parse("http://127.0.0.1:9/").unwrap()).unwrap();

    for id in ["", "..", "../points", "a/b", "a?b", "a#b", "%2e%2e"] {
        let error = client.delete_session(id).await.unwrap_err();
        assert_eq!(error, CaptureClientError::InvalidSessionId(id.into()));
    }
}

#[test]
fn the_default_timeouts_outlast_the_backend() {
    let timeouts = CaptureTimeouts::default();

    assert!(timeouts.request >= Duration::from_secs(20));
    assert!(timeouts.upload >= Duration::from_secs(20));
    assert!(timeouts.slow >= Duration::from_secs(60));
}
