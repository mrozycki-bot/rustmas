use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};
use webapi_model::capture::{CaptureKind, CapturePoint, CaptureStep};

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
            name: None,
        })
        .await
        .unwrap_err();

    assert_eq!(
        error,
        CaptureClientError::Api {
            status: 409,
            message: "busy".into(),
            detail: None,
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

const DETECTIONS: &str = r#"{"attempt":2,"width":4,"height":3,"detections":[{"index":0,"x":1,"y":2,"confidence":0.9,"detected":true,"skipped":false,"rejected":true}]}"#;

#[tokio::test]
async fn rejecting_and_restoring_send_the_lights_and_the_attempt() {
    let (url, mut requests) = server("200 OK", "application/json", DETECTIONS).await;
    let client = CaptureClient::new(url).unwrap();
    let request = CaptureLightsRequest {
        lights: vec![0, 5],
        attempt: Some(2),
    };

    let detections = client
        .reject_lights("1", CaptureView::Front, &request)
        .await
        .unwrap();
    client
        .restore_lights("1", CaptureView::Front, &request)
        .await
        .unwrap();

    assert_eq!(detections.attempt, 2);
    assert!(detections.detections[0].rejected);
    for action in ["reject", "restore"] {
        let received = requests.recv().await.unwrap();
        assert_eq!(
            received.request_line,
            format!("POST /capture/sessions/1/views/front/{action}/ HTTP/1.1")
        );
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&received.body).unwrap(),
            serde_json::json!({"lights": [0, 5], "attempt": 2})
        );
    }
}

#[tokio::test]
async fn marking_the_trunk_sends_the_point_or_null() {
    let (url, mut requests) = server("200 OK", "application/json", DETECTIONS).await;
    let client = CaptureClient::new(url).unwrap();
    let marked = (
        Some(CapturePoint { x: 3, y: 1 }),
        serde_json::json!({"trunk": {"x": 3, "y": 1}, "attempt": 2}),
    );
    let removed = (None, serde_json::json!({"trunk": null, "attempt": 2}));

    for (trunk, body) in [marked, removed] {
        let request = CaptureTrunkRequest {
            trunk,
            attempt: Some(2),
        };
        client
            .mark_trunk("1", CaptureView::Left, &request)
            .await
            .unwrap();
        let received = requests.recv().await.unwrap();
        assert_eq!(
            received.request_line,
            "POST /capture/sessions/1/views/left/trunk/ HTTP/1.1"
        );
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&received.body).unwrap(),
            body
        );
    }
}

#[tokio::test]
async fn the_raw_reference_is_returned_with_its_type() {
    let (url, mut requests) = server("200 OK", "image/jpeg", "JPEG").await;
    let client = CaptureClient::new(url).unwrap();

    let (content_type, bytes) = client.reference_raw("1", CaptureView::Back).await.unwrap();

    assert_eq!(content_type, "image/jpeg");
    assert_eq!(bytes, b"JPEG");
    assert_eq!(
        requests.recv().await.unwrap().request_line,
        "GET /capture/sessions/1/views/back/reference/raw/ HTTP/1.1"
    );
}

#[tokio::test]
async fn a_light_picture_names_the_attempt() {
    let (url, mut requests) = server("200 OK", "image/png", "PNG").await;
    let client = CaptureClient::new(url).unwrap();

    let (content_type, bytes) = client
        .light_picture("1", CaptureView::Left, 7, CapturePicture::On, Some(2))
        .await
        .unwrap();

    assert_eq!(content_type, "image/png");
    assert_eq!(bytes, b"PNG");
    assert_eq!(
        requests.recv().await.unwrap().request_line,
        "GET /capture/sessions/1/views/left/lights/7/on/?attempt=2 HTTP/1.1"
    );
}

#[test]
fn pictures_have_addresses_for_browsers() {
    let url = "http://localhost:8081/api/".parse().unwrap();
    let client = CaptureClient::new(url).unwrap();
    let view = CaptureView::Left;

    assert_eq!(
        client.reference_raw_url("1", view, Some(3)).unwrap(),
        "http://localhost:8081/api/capture/sessions/1/views/left/reference/raw/?attempt=3"
    );
    assert_eq!(
        client
            .light_picture_url("1", view, 7, CapturePicture::On, None)
            .unwrap(),
        "http://localhost:8081/api/capture/sessions/1/views/left/lights/7/on/"
    );
    assert!(client.reference_raw_url("..", view, None).is_err());
}

#[tokio::test]
async fn a_page_is_not_taken_for_the_reference() {
    let (url, _requests) = server("200 OK", "text/html", "<html>").await;
    let client = CaptureClient::new(url).unwrap();

    let error = client
        .reference_raw("1", CaptureView::Back)
        .await
        .unwrap_err();

    assert!(matches!(
        error,
        CaptureClientError::Unexpected { status: 200, .. }
    ));
}

#[tokio::test]
async fn the_result_is_read_as_json() {
    let (url, mut requests) = server(
        "200 OK",
        "application/json",
        r#"{"points":[[1.0,2.0,3.0],[-1.0,-1.0,-1.0]]}"#,
    )
    .await;
    let client = CaptureClient::new(url).unwrap();

    let result = client.result("1").await.unwrap();

    assert_eq!(result.points.len(), 2);
    assert_eq!(result.points[1], (-1.0, -1.0, -1.0));
    assert_eq!(
        requests.recv().await.unwrap().request_line,
        "GET /capture/sessions/1/result/ HTTP/1.1"
    );
}

#[tokio::test]
async fn structured_api_errors_are_parsed_and_unknown_codes_ignored() {
    let (url, _requests) = server(
        "422 Unprocessable Entity",
        "application/json",
        r#"{"error":"missing completed views: right, back, left","code":"missing_views","views":["right","back","left"]}"#,
    )
    .await;
    let client = CaptureClient::new(url).unwrap();
    let error = client.result("1").await.unwrap_err();
    assert_eq!(
        error,
        CaptureClientError::Api {
            status: 422,
            message: "missing completed views: right, back, left".into(),
            detail: Some(webapi_model::capture::CaptureErrorDetail::MissingViews {
                views: vec![CaptureView::Right, CaptureView::Back, CaptureView::Left],
            }),
        }
    );

    let (url, _requests) = server(
        "422 Unprocessable Entity",
        "application/json",
        r#"{"error":"some future problem","code":"future_code","extra":1}"#,
    )
    .await;
    let client = CaptureClient::new(url).unwrap();
    let error = client.result("1").await.unwrap_err();
    assert_eq!(
        error,
        CaptureClientError::Api {
            status: 422,
            message: "some future problem".into(),
            detail: None,
        }
    );
}

#[tokio::test]
async fn start_upload_light_resolves_on_headers_before_body_finishes() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let (release_body, wait_release) = tokio::sync::oneshot::channel::<()>();
    let (header_tx, mut header_rx) = mpsc::unbounded_channel::<String>();

    tokio::spawn(async move {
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
            data.extend_from_slice(&chunk[..n]);
        };
        while data.len() < start + length {
            let n = socket.read(&mut chunk).await.unwrap();
            data.extend_from_slice(&chunk[..n]);
        }
        let _ = header_tx.send(head);

        // Flush 200 OK headers + X-Lights-Ready + leading whitespace chunk immediately.
        let head_out = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: application/json\r\n",
            "X-Lights-Ready: true\r\n",
            "Transfer-Encoding: chunked\r\n",
            "Connection: close\r\n\r\n",
            "1\r\n \r\n"
        );
        socket.write_all(head_out.as_bytes()).await.unwrap();
        socket.flush().await.unwrap();

        // Hold the JSON body until the test explicitly releases it.
        let _ = wait_release.await;
        let body = format!("{:x}\r\n{STEP}\r\n0\r\n\r\n", STEP.len());
        socket.write_all(body.as_bytes()).await.unwrap();
        socket.shutdown().await.ok();
    });

    let client = CaptureClient::new(url).unwrap();
    let pending = client
        .start_upload_light(
            "1",
            CaptureView::Front,
            0,
            CapturePicture::Off,
            Some(1),
            vec![1, 2],
        )
        .await
        .unwrap();

    // Headers arrived before the body was released!
    assert!(pending.lights_ready());
    let req_headers = header_rx.recv().await.unwrap();
    assert!(req_headers.contains("x-early-lights: 1"), "{req_headers}");

    // Now release the body and finish.
    release_body.send(()).unwrap();
    let response = pending.finish().await.unwrap();
    assert_eq!(response.attempt, 3);
    assert_eq!(response.step, CaptureStep::Reference);
}

#[tokio::test]
async fn start_upload_light_reports_late_error_in_200_body() {
    let (url, _requests) = server(
        "200 OK",
        "application/json",
        r#" {"error":"cannot decode the JPEG picture","status":422}"#,
    )
    .await;
    let client = CaptureClient::new(url).unwrap();
    let pending = client
        .start_upload_light(
            "1",
            CaptureView::Front,
            0,
            CapturePicture::Off,
            Some(1),
            vec![1],
        )
        .await
        .unwrap();
    assert!(!pending.lights_ready());
    let err = pending.finish().await.unwrap_err();
    assert_eq!(
        err,
        CaptureClientError::Api {
            status: 422,
            message: "cannot decode the JPEG picture".into(),
            detail: None,
        }
    );
}
