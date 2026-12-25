//! The capture protocol: sessions, steps and the lights.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use image::ImageFormat;
use lightfx::Color;
use rustmas_animator::{Controller, light_client::combined::CombinedLightClient};
use rustmas_light_detection::{DETECTION_VERSION, POSITIONS_VERSION};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::sleep,
};

use super::{
    super::{lights::ActiveSession, storage::SessionId},
    harness::*,
};

const OFF: Color = Color { r: 0, g: 0, b: 0 };
const ON: Color = Color {
    r: 255,
    g: 255,
    b: 255,
};
const GRAY: Color = Color {
    r: 128,
    g: 128,
    b: 128,
};

fn lit(frame: &[Color]) -> Vec<(usize, Color)> {
    frame
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, color)| color != OFF)
        .collect()
}

#[actix_web::test]
async fn a_full_3d_session() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;

    let created = ok(
        "create",
        backend
            .post_json(
                "/capture/sessions/",
                json!({ "kind": "3d", "light_count": TREE_LIGHTS }),
            )
            .await,
    );
    let session = created["id"].as_str().unwrap().to_owned();
    assert_eq!(created["active"], true);
    assert_eq!(created["lights_ready"], false);
    assert_eq!(created["physical_endpoints"], 0);
    assert_eq!(created["current_view"], Value::Null);
    assert_eq!(created["debug_images"], false);
    assert_eq!(created["views"].as_array().unwrap().len(), 4);
    assert_eq!(view_status(&created, "front")["latest"], Value::Null);
    assert!(backend.lights_reserved().await);
    let base = format!("/capture/sessions/{session}");

    for view in VIEWS {
        let aimed = backend.act(&format!("{base}/views/{view}/aim/")).await;
        assert_eq!(aimed["lights_ready"], false);
        // All lights of the session, and nothing beyond them.
        let frame = backend.observer.last();
        assert_eq!(
            lit(&frame),
            (0..TREE_LIGHTS).map(|i| (i, GRAY)).collect::<Vec<_>>()
        );

        let started = backend.start_view(&session, view).await;
        assert_eq!(
            started,
            json!({ "attempt": 1, "step": light(0, "off"), "lights_ready": true })
        );
        assert_eq!(lit(&backend.observer.last()), []);

        let positions = tree_view(view);
        for (index, position) in positions.iter().copied().enumerate() {
            let off = ok(
                "off",
                backend
                    .upload_light(&session, view, index, "off", png(None))
                    .await,
            );
            assert_eq!(
                off,
                json!({ "attempt": 1, "step": light(index, "on"), "lights_ready": true })
            );
            assert_eq!(lit(&backend.observer.last()), [(index, ON)]);

            let on = ok(
                "on",
                backend
                    .upload_light(&session, view, index, "on", png(position))
                    .await,
            );
            let (x, y) = found_at(position.unwrap());
            assert_eq!(on["detection"]["index"], index);
            assert_eq!(on["detection"]["x"], x);
            assert_eq!(on["detection"]["y"], y);
            assert_eq!(on["detection"]["confidence"], 1.0);
            assert_eq!(on["lights_ready"], true);
            let next = if index + 1 < TREE_LIGHTS {
                light(index + 1, "off")
            } else {
                reference_step()
            };
            assert_eq!(on["step"], next);
        }
        assert_eq!(
            lit(&backend.observer.last()),
            (0..TREE_LIGHTS).map(|i| (i, GRAY)).collect::<Vec<_>>()
        );

        let done = ok(
            "reference",
            backend.upload_reference(&session, view, jpeg(None)).await,
        );
        assert_eq!(
            done,
            json!({ "attempt": 1, "step": complete_step(), "lights_ready": true })
        );

        let status = backend.status(&session).await;
        assert_eq!(status["current_view"], view);
        let completed = &view_status(&status, view)["completed"];
        assert_eq!(completed["attempt"], 1);
        assert_eq!(completed["step"], complete_step());
        assert_eq!(completed["detected"], TREE_LIGHTS);
        assert_eq!(completed["skipped"], 0);
        assert_eq!(completed["rejected"], 0);
    }

    // The saved pictures.
    let view = format!("{base}/views/right");
    let position = tree_view("right")[3];
    let (status, content_type, off) = backend.bytes(&format!("{view}/lights/3/off/")).await;
    assert_eq!((status, content_type.as_str()), (200, "image/png"));
    assert_eq!(off, png(None), "uploads are stored unchanged");
    let (_, _, on) = backend.bytes(&format!("{view}/lights/3/on/")).await;
    assert_eq!(on, png(position));
    let (status, content_type, marked) = backend.bytes(&format!("{view}/lights/3/marked/")).await;
    assert_eq!((status, content_type.as_str()), (200, "image/jpeg"));
    let marked = image::load_from_memory(&marked).unwrap().into_rgb8();
    assert_eq!(marked.dimensions(), (WIDTH, HEIGHT));
    // The ring is 20 pixels around the detection.
    let (x, y) = found_at(position.unwrap());
    let ring = marked.get_pixel(x as u32 + 20, y as u32);
    assert!(ring[1] > 180 && ring[0] < 90, "{ring:?}");
    let (status, content_type, raw) = backend.bytes(&format!("{view}/reference/raw/")).await;
    assert_eq!((status, content_type.as_str()), (200, "image/jpeg"));
    assert_eq!(raw, jpeg(None));
    let (status, _, reference) = backend.bytes(&format!("{view}/reference/")).await;
    assert_eq!(status, 200);
    assert_ne!(reference, raw, "the reference picture is marked");
    for index in 0..TREE_LIGHTS {
        let (status, ..) = backend
            .bytes(&format!("{view}/lights/{index}/marked/"))
            .await;
        assert_eq!(status, 200);
    }
    // No debug images unless asked for.
    assert_error(
        backend.get(&format!("{view}/lights/3/debug/3_diff/")).await,
        404,
    );

    // The view CSV and the detections agree.
    let csv = backend.view_csv(&session, "right").await;
    let rows = rustmas_light_detection::read_view(csv.as_slice()).unwrap();
    let detections = backend.read(&format!("{view}/detections/")).await;
    assert_eq!(detections["attempt"], 1);
    assert_eq!(detections["width"], WIDTH);
    assert_eq!(detections["height"], HEIGHT);
    assert_eq!(
        detections["detections"].as_array().unwrap().len(),
        TREE_LIGHTS
    );
    for (index, row) in rows.iter().enumerate() {
        // Measurements are kept exactly while the view is being captured.
        assert_eq!(row.confidence, 1.0);
        let detection = &detections["detections"][index];
        assert_eq!(
            detection,
            &json!({
                "index": index, "x": row.inner.0, "y": row.inner.1, "confidence": row.confidence,
                "detected": true, "skipped": false, "rejected": false, "to_check": false
            })
        );
    }

    // The result is what the computation gives for the view CSV files.
    let result = backend.result_csv(&session).await;
    let mut views = Vec::new();
    for view in VIEWS {
        let csv = backend.view_csv(&session, view).await;
        views.push(rustmas_light_detection::read_view(csv.as_slice()).unwrap());
    }
    let positions =
        rustmas_light_detection::compute_3d(&views[0], &views[1], &views[2], &views[3]).unwrap();
    let mut expected = Vec::new();
    rustmas_light_detection::write_positions(&mut expected, &positions).unwrap();
    assert_eq!(result, expected);
    let points = backend.read(&format!("{base}/result/")).await;
    let parsed = rustmas_light_detection::read_coordinates(result.as_slice()).unwrap();
    let trunk = json!({ "x": false, "z": false });
    let versions = json!({
        "positions": POSITIONS_VERSION,
        "detections": VIEWS.map(|view| (view, DETECTION_VERSION)).into_iter().collect::<BTreeMap<_, _>>(),
    });
    assert_eq!(
        points,
        json!({ "points": parsed, "trunk": trunk, "versions": versions })
    );
    assert_eq!(parsed.len(), TREE_LIGHTS);

    let list = backend.read("/capture/sessions/").await;
    let summary = &list["sessions"][0];
    assert_eq!(summary["id"], session.as_str());
    assert_eq!(summary["state"], "active");
    assert_eq!(summary["complete"], true);
    assert_eq!(summary["completed_views"], json!(VIEWS));
    let on_disk: usize = files_under(&dir.session(&session))
        .iter()
        .map(|(_, content)| content.len())
        .sum();
    assert_eq!(summary["size_bytes"], on_disk);

    // Releasing gives the lights back to the animation, which is off here.
    assert_eq!(backend.act(&format!("{base}/release/")).await, Value::Null);
    assert_eq!(backend.act(&format!("{base}/release/")).await, Value::Null);
    assert!(!backend.lights_reserved().await);
    eventually(|| async { lit(&backend.observer.last()).is_empty() }).await;
    assert_eq!(backend.status(&session).await["active"], false);

    assert_eq!(backend.act(&format!("{base}/delete/")).await, Value::Null);
    assert!(!dir.session(&session).exists());
    assert_error(backend.get(&format!("{base}/")).await, 404);
    assert_error(backend.post(&format!("{base}/delete/")).await, 404);
    let list = backend.read("/capture/sessions/").await;
    assert_eq!(list["sessions"], json!([]));
    assert_eq!(list["physical_endpoints"], json!(0));
    assert!(
        list["available_space_bytes"]
            .as_u64()
            .is_some_and(|n| n > 0)
    );
}

#[actix_web::test]
async fn a_2d_session_has_only_the_front_view() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let lights = [Some((20, 20)), Some((60, 30)), None, Some((100, 90))];
    let session = backend.create("2d", lights.len()).await;
    let base = format!("/capture/sessions/{session}");
    assert_eq!(
        backend.status(&session).await["views"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    for view in ["right", "back", "left"] {
        for action in ["aim", "start", "sync", "reject", "restore"] {
            let path = format!("{base}/views/{view}/{action}/");
            let answer = if action == "reject" || action == "restore" {
                backend.post_json(&path, json!({ "lights": [] })).await
            } else {
                backend.post(&path).await
            };
            assert_error(answer, 400);
        }
        assert_error(
            backend.upload_reference(&session, view, png(None)).await,
            400,
        );
    }

    let (status, body) = backend.get(&format!("{base}/result/")).await;
    let message = assert_error((status, body.clone()), 422);
    assert!(message.contains("front"), "{message}");
    assert_eq!(body["code"], "missing_views");
    assert_eq!(body["views"], json!(["front"]));

    backend.capture_view(&session, "front", &lights).await;

    let result = backend.result_csv(&session).await;
    let points = rustmas_light_detection::read_coordinates(result.as_slice()).unwrap();
    // Pixels (19, 19), (59, 29) and (99, 89), scaled to fit [-1, 1] across, with y up. The third
    // light, which wasn't found, is filled in between its neighbours.
    let expected = [
        (-1.0, 0.875, 0.0),
        (0.0, 0.625, 0.0),
        (0.5, -0.125, 0.0),
        (1.0, -0.875, 0.0),
    ];
    for (point, expected) in points.iter().zip(expected) {
        assert!(
            (point.0 - expected.0).abs() < 1e-12
                && (point.1 - expected.1).abs() < 1e-12
                && point.2 == expected.2,
            "{points:?}"
        );
    }
    let list = backend.read("/capture/sessions/").await;
    assert_eq!(list["sessions"][0]["complete"], true);
    assert_eq!(list["sessions"][0]["kind"], "2d");
}

#[actix_web::test]
async fn uploads_must_fit_the_state() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("3d", 2).await;
    let base = format!("/capture/sessions/{session}");
    let upload = |view: &'static str, index: usize, picture: &'static str| {
        backend.upload_light(&session, view, index, picture, png(None))
    };

    // Nothing has been started.
    assert_error(upload("front", 0, "off").await, 409);
    assert_error(
        backend.post(&format!("{base}/views/front/sync/")).await,
        409,
    );
    assert_error(
        backend
            .post(&format!("{base}/views/front/lights/0/skip/"))
            .await,
        409,
    );

    backend.start_view(&session, "front").await;
    assert_error(upload("front", 0, "on").await, 409);
    assert_error(upload("front", 1, "off").await, 409);
    assert_error(upload("right", 0, "off").await, 409);
    assert_error(
        backend.upload_reference(&session, "front", png(None)).await,
        409,
    );
    assert_error(
        backend
            .post(&format!("{base}/views/front/lights/1/skip/"))
            .await,
        409,
    );
    assert_error(
        backend
            .post(&format!("{base}/views/right/lights/0/skip/"))
            .await,
        409,
    );
    assert_error(upload("front", 2, "off").await, 400);
    assert_error(upload("top", 0, "off").await, 400);
    assert_error(
        backend
            .upload(&format!("{base}/views/front/lights/x/off/"), png(None))
            .await,
        400,
    );
    assert_error(
        backend
            .upload(&format!("{base}/views/front/lights/-1/off/"), png(None))
            .await,
        400,
    );

    // A lost response: the same upload again is refused, and the status tells how to go on.
    ok("off", upload("front", 0, "off").await);
    assert_error(upload("front", 0, "off").await, 409);
    let status = backend.status(&session).await;
    assert_eq!(
        view_status(&status, "front")["latest"]["step"],
        light(0, "on")
    );
    assert_eq!(status["lights_ready"], true);

    // Aiming and activating need a sync before the next upload.
    for action in ["views/right/aim/", "activate/"] {
        let answer = backend.act(&format!("{base}/{action}")).await;
        assert_eq!(answer["lights_ready"], false);
        assert_eq!(answer["current_view"], "front");
        assert_error(upload("front", 0, "on").await, 409);
        let synced = backend.act(&format!("{base}/views/front/sync/")).await;
        assert_eq!(
            synced,
            json!({ "attempt": 1, "step": light(0, "on"), "lights_ready": true })
        );
        assert_eq!(lit(&backend.observer.last()), [(0, ON)]);
        // Syncing again changes nothing.
        backend.act(&format!("{base}/views/front/sync/")).await;
    }
    assert_error(
        backend.post(&format!("{base}/views/right/sync/")).await,
        409,
    );
    ok("on", upload("front", 0, "on").await);

    // An inactive session accepts nothing.
    backend.act(&format!("{base}/release/")).await;
    assert_error(upload("front", 1, "off").await, 409);
    assert_error(
        backend.post(&format!("{base}/views/front/sync/")).await,
        409,
    );
    assert_error(backend.post(&format!("{base}/views/front/aim/")).await, 409);
    assert_error(
        backend.post(&format!("{base}/views/front/start/")).await,
        409,
    );
    assert_error(
        backend
            .post(&format!("{base}/views/front/lights/1/skip/"))
            .await,
        409,
    );

    // A view without a completed attempt has nothing to review.
    for path in [
        "views/front/detections/",
        "views/front/csv/",
        "views/left/csv/",
    ] {
        assert_error(backend.get(&format!("{base}/{path}")).await, 422);
    }
    assert_error(
        backend
            .post_json(
                &format!("{base}/views/front/reject/"),
                json!({ "lights": [0] }),
            )
            .await,
        422,
    );
    assert_error(
        backend
            .get(&format!("{base}/views/front/reference/raw/"))
            .await,
        404,
    );
    assert_error(
        backend
            .get(&format!("{base}/views/left/lights/0/off/"))
            .await,
        404,
    );
    assert_error(
        backend
            .get(&format!("{base}/views/front/lights/1/off/"))
            .await,
        404,
    );
}

#[actix_web::test]
async fn invalid_requests_are_refused() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;

    for body in [
        json!({ "kind": "3d", "light_count": 0 }),
        json!({ "kind": "3d", "light_count": 21846 }),
        json!({ "kind": "3d", "light_count": -1 }),
        json!({ "kind": "3d", "light_count": 1.5 }),
        json!({ "kind": "4d", "light_count": 10 }),
        json!({ "light_count": 10 }),
        json!([]),
    ] {
        assert_error(backend.post_json("/capture/sessions/", body).await, 400);
    }
    assert_error(backend.post("/capture/sessions/").await, 400);
    assert_error(
        backend
            .upload("/capture/sessions/", b"{\"kind\":".to_vec())
            .await,
        400,
    );
    assert!(!backend.lights_reserved().await);
    let list = backend.read("/capture/sessions/").await;
    assert_eq!(list["sessions"], json!([]));
    assert_eq!(list["physical_endpoints"], json!(0));
    assert!(
        list["available_space_bytes"]
            .as_u64()
            .is_some_and(|n| n > 0)
    );

    // The largest number of lights.
    let session = backend.create("2d", 21845).await;
    backend.start_view(&session, "front").await;
    assert_eq!(backend.observer.last().len(), 21845);

    assert_error(backend.get("/capture/nothing/").await, 404);
    assert_error(
        backend.get("/capture/sessions/20000101-000000-000/").await,
        404,
    );
}

#[actix_web::test]
async fn paths_cannot_leave_the_session() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("3d", 1).await;
    // Something to aim at, next to the sessions.
    std::fs::write(dir.captures().join("session.json"), "{}").unwrap();
    std::fs::write(dir.captures().join("sessions").join("session.json"), "{}").unwrap();

    // Sent as they are, as the HTTP client would resolve `..` itself.
    for id in [
        "..",
        ".",
        "%2E%2E",
        "..%2F..",
        "%2E%2E%2F%2E%2E",
        "%2Fetc",
        "1%2F..%2F..",
        "abc",
        "-1",
        "1.2",
        "%00",
    ] {
        for (method, action) in [("GET", ""), ("POST", "delete/"), ("POST", "activate/")] {
            let target = format!("/capture/sessions/{id}/{action}");
            let status = raw_request(&backend, method, &target).await;
            assert!(
                status == 404 || status == 400,
                "{method} {target}: {status}"
            );
        }
    }
    assert!(dir.captures().join("session.json").exists());
    assert!(dir.session(&session).exists());

    let base = format!("/capture/sessions/{session}/views");
    for target in [
        "%2E%2E/csv/",
        "../csv/",
        "%2E%2E%2F%2E%2E/csv/",
        "front/lights/0/debug/%2E%2E/",
        "front/lights/0/debug/..%2F..%2Fsession.json/",
        "front/lights/%2E%2E/off/",
        "front/lights/..%2F0/off/",
    ] {
        let status = raw_request(&backend, "GET", &format!("{base}/{target}")).await;
        assert!(status == 404 || status == 400, "{target}: {status}");
    }
}

/// Sends a request line exactly as given and returns the status.
async fn raw_request(backend: &Backend, method: &str, target: &str) -> u16 {
    let mut stream = TcpStream::connect(backend.address).await.unwrap();
    let request = format!(
        "{method} {target} HTTP/1.1\r\nHost: test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    read_status(&mut stream).await
}

async fn read_status(stream: &mut TcpStream) -> u16 {
    let mut response = [0; 12];
    stream.read_exact(&mut response).await.unwrap();
    std::str::from_utf8(&response[9..])
        .unwrap()
        .parse()
        .unwrap()
}

#[actix_web::test]
async fn bad_pictures_change_nothing() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("2d", 2).await;
    backend.start_view(&session, "front").await;

    let truncated = |mut bytes: Vec<u8>| {
        bytes.truncate(bytes.len() / 2);
        bytes
    };
    let huge = {
        let picture = image::RgbImage::new(4097, 1);
        encoded(&picture, ImageFormat::Png)
    };
    for step in ["off", "on"] {
        let before = files_under(&dir.session(&session));
        let upload = |bytes: Vec<u8>| backend.upload_light(&session, "front", 0, step, bytes);

        assert_error(upload(Vec::new()).await, 415);
        assert_error(upload(b"not a picture".to_vec()).await, 415);
        assert_error(upload(b"GIF89a\x01\x00\x01\x00".to_vec()).await, 415);
        assert_error(upload(truncated(jpeg(None))).await, 422);
        assert_error(upload(truncated(png(None))).await, 422);
        assert_error(upload(png(None)[..20].to_vec()).await, 422);
        assert_error(upload(vec![0xff, 0xd8, 0xff, 0xd9]).await, 422);
        assert_error(upload(huge.clone()).await, 422);
        if step == "on" {
            let other_size = encoded(&image::RgbImage::new(WIDTH, HEIGHT + 1), ImageFormat::Png);
            let message = assert_error(upload(other_size).await, 422);
            assert!(message.contains("160x121"), "{message}");
        }

        assert_eq!(files_under(&dir.session(&session)), before);
        let status = backend.status(&session).await;
        assert_eq!(
            view_status(&status, "front")["latest"]["step"],
            light(0, step)
        );
        assert_eq!(status["lights_ready"], true);
        ok(step, upload(jpeg(None)).await);
    }

    // Later pictures of the attempt must have the size of its first one too.
    let other_size = encoded(&image::RgbImage::new(8, 8), ImageFormat::Png);
    assert_error(
        backend
            .upload_light(&session, "front", 1, "off", other_size.clone())
            .await,
        422,
    );
    backend.capture_light(&session, "front", 1, None).await;
    assert_error(
        backend
            .upload_reference(&session, "front", other_size.clone())
            .await,
        422,
    );
    assert_error(
        backend
            .upload_reference(&session, "front", truncated(png(None)))
            .await,
        422,
    );

    // A new attempt can have another size.
    backend.start_view(&session, "front").await;
    ok(
        "off",
        backend
            .upload_light(&session, "front", 0, "off", other_size)
            .await,
    );
}

#[actix_web::test]
async fn oversized_uploads_are_refused() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("2d", 1).await;
    backend.start_view(&session, "front").await;
    let path = format!("/capture/sessions/{session}/views/front/lights/0/off/");

    // Only announces the size, as the answer comes without waiting for the body.
    let mut stream = TcpStream::connect(backend.address).await.unwrap();
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: test\r\nContent-Length: {}\r\n\r\n",
        15 * 1024 * 1024 + 1
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    assert_eq!(read_status(&mut stream).await, 413);
    let mut rest = Vec::new();
    let _ = stream.read_to_end(&mut rest).await;
    assert!(String::from_utf8_lossy(&rest).contains(r#"{"error":"the body is too large"}"#));

    // Without a length, it is noticed while reading.
    let mut stream = TcpStream::connect(backend.address).await.unwrap();
    let head = format!("POST {path} HTTP/1.1\r\nHost: test\r\nTransfer-Encoding: chunked\r\n\r\n");
    stream.write_all(head.as_bytes()).await.unwrap();
    let chunk = vec![0; 1024 * 1024];
    let (mut reading, mut writing) = stream.into_split();
    let writer = actix_web::rt::spawn(async move {
        for _ in 0..16 {
            let head = format!("{:x}\r\n", chunk.len());
            if writing.write_all(head.as_bytes()).await.is_err()
                || writing.write_all(&chunk).await.is_err()
                || writing.write_all(b"\r\n").await.is_err()
            {
                break;
            }
        }
        writing
    });
    let mut response = [0; 12];
    reading.read_exact(&mut response).await.unwrap();
    assert_eq!(&response[9..], b"413");
    writer.abort();

    // A body of just the largest size is read, and found not to be a picture.
    assert_error(backend.upload(&path, vec![0; 15 * 1024 * 1024]).await, 415);
    // Larger than the default limit of actix, with data after the end of the picture.
    let mut large = jpeg(None);
    large.resize(3 * 1024 * 1024, 0);
    ok("large", backend.upload(&path, large).await);
}

#[actix_web::test]
async fn an_upload_cut_off_by_a_disconnect_changes_nothing() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("2d", 1).await;
    backend.start_view(&session, "front").await;
    let before = files_under(&dir.session(&session));
    let half = |mut picture: Vec<u8>| {
        picture.truncate(picture.len() / 2);
        picture
    };
    let announced = |picture: &[u8]| format!("Content-Length: {}", picture.len());
    let (png, jpeg) = (png(None), jpeg(None));

    let requests = [
        // Less than announced. The server takes the end of the connection for the end of the
        // body, so this is noticed by its length, even if what arrived is a whole picture.
        (announced(&png), half(png.clone())),
        (announced(&jpeg), half(jpeg.clone())),
        ("Content-Length: 100000".into(), png.clone()),
        // Without a length, only the picture itself can tell: the last chunk never comes.
        (
            "Transfer-Encoding: chunked".into(),
            chunk(&half(png.clone())),
        ),
        (
            "Transfer-Encoding: chunked".into(),
            chunk(&half(jpeg.clone())),
        ),
    ];
    for (header, body) in requests {
        for half_close in [true, false] {
            let mut stream = TcpStream::connect(backend.address).await.unwrap();
            let mut request = format!(
                "POST /capture/sessions/{session}/views/front/lights/0/off/ HTTP/1.1\r\n\
                 Host: test\r\n{header}\r\n\r\n"
            )
            .into_bytes();
            request.extend(&body);
            stream.write_all(&request).await.unwrap();
            sleep(Duration::from_millis(50)).await;
            if half_close {
                // Still listens for the answer.
                stream.shutdown().await.unwrap();
                let mut answer = Vec::new();
                let _ = stream.read_to_end(&mut answer).await;
                assert!(!answer.starts_with(b"HTTP/1.1 200"), "{header}");
            } else {
                drop(stream);
                sleep(Duration::from_millis(100)).await;
            }

            let status = backend.status(&session).await;
            assert_eq!(
                view_status(&status, "front")["latest"]["step"],
                light(0, "off"),
                "{header}"
            );
            assert_eq!(files_under(&dir.session(&session)), before);
        }
    }
    ok(
        "off",
        backend.upload_light(&session, "front", 0, "off", png).await,
    );
}

/// A chunk of a body with chunked encoding.
fn chunk(data: &[u8]) -> Vec<u8> {
    let mut chunk = format!("{:x}\r\n", data.len()).into_bytes();
    chunk.extend(data);
    chunk.extend(b"\r\n");
    chunk
}

#[actix_web::test]
async fn an_accepted_upload_is_finished_after_the_client_disconnects() {
    let dir = TestDir::new();
    let mock = MockLight::start().await;
    let backend = Backend::start_with(&dir, Options::held_light(&mock)).await;
    let session = backend.create("2d", 2).await;
    backend.start_view(&session, "front").await;
    mock.set(LightMode::Hold);
    let sent = mock.count();

    let picture = png(None);
    let mut stream = TcpStream::connect(backend.address).await.unwrap();
    let mut request = format!(
        "POST /capture/sessions/{session}/views/front/lights/0/off/ HTTP/1.1\r\n\
         Host: test\r\nContent-Length: {}\r\n\r\n",
        picture.len()
    )
    .into_bytes();
    request.extend(picture);
    stream.write_all(&request).await.unwrap();
    // The lights are being set, so the upload has been accepted.
    mock.wait_for_more_than(sent).await;
    // Closes with a reset instead of an orderly end.
    stream.set_linger(Some(Duration::ZERO)).unwrap();
    drop(stream);
    sleep(Duration::from_millis(100)).await;

    let status = backend.status(&session).await;
    assert_eq!(
        view_status(&status, "front")["latest"]["step"],
        light(0, "on")
    );
    assert_eq!(status["lights_ready"], false);

    mock.set(LightMode::Accept);
    eventually(|| async { backend.status(&session).await["lights_ready"] == true }).await;
    ok(
        "on",
        backend
            .upload_light(&session, "front", 0, "on", png(None))
            .await,
    );
    mock.stop().await;
}

#[actix_web::test]
async fn redoing_a_view() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let first = [Some((20, 20)), Some((60, 30)), Some((100, 90))];
    let session = backend.create("2d", first.len()).await;
    let base = format!("/capture/sessions/{session}");
    backend.capture_view(&session, "front", &first).await;
    ok(
        "reject",
        backend
            .post_json(
                &format!("{base}/views/front/reject/"),
                json!({ "lights": [1] }),
            )
            .await,
    );
    let first_result = backend.result_csv(&session).await;
    let first_files = files_under(&dir.session(&session).join("front/attempt-1"));

    // Half a redo: the completed attempt still counts.
    let second = [Some((30, 100)), Some((90, 40)), Some((150, 30))];
    backend.start_view(&session, "front").await;
    backend.capture_light(&session, "front", 0, second[0]).await;
    let status = backend.status(&session).await;
    let view = view_status(&status, "front");
    assert_eq!(view["latest"]["attempt"], 2);
    assert_eq!(view["latest"]["step"], light(1, "off"));
    assert_eq!(view["latest"]["detected"], 1);
    assert_eq!(view["latest"]["rejected"], 0);
    assert_eq!(view["completed"]["attempt"], 1);
    assert_eq!(view["completed"]["rejected"], 1);
    assert_eq!(backend.result_csv(&session).await, first_result);
    let detections = backend
        .read(&format!("{base}/views/front/detections/"))
        .await;
    assert_eq!(detections["attempt"], 1);
    assert_eq!(detections["detections"][1]["rejected"], true);
    // Pictures are those of the latest attempt, except for the one to review against.
    let (_, _, on) = backend
        .bytes(&format!("{base}/views/front/lights/0/on/"))
        .await;
    assert_eq!(on, png(second[0]));
    assert_error(
        backend
            .get(&format!("{base}/views/front/lights/1/on/"))
            .await,
        404,
    );
    assert_error(
        backend.get(&format!("{base}/views/front/reference/")).await,
        404,
    );
    let (status, ..) = backend
        .bytes(&format!("{base}/views/front/reference/raw/"))
        .await;
    assert_eq!(status, 200);

    // Starting over leaves the unfinished attempt alone.
    backend.start_view(&session, "front").await;
    assert_eq!(
        view_status(&backend.status(&session).await, "front")["latest"]["attempt"],
        3
    );
    for (index, &position) in second.iter().enumerate() {
        backend
            .capture_light(&session, "front", index, position)
            .await;
    }
    ok(
        "reference",
        backend.upload_reference(&session, "front", png(None)).await,
    );

    let detections = backend
        .read(&format!("{base}/views/front/detections/"))
        .await;
    assert_eq!(detections["attempt"], 3);
    assert_eq!(
        detections["detections"][1]["x"],
        found_at(second[1].unwrap()).0
    );
    assert_eq!(detections["detections"][1]["rejected"], false);
    assert_ne!(backend.result_csv(&session).await, first_result);
    assert_eq!(
        files_under(&dir.session(&session).join("front/attempt-1")),
        first_files
    );
    assert!(
        dir.session(&session)
            .join("front/attempt-2/img/on/000.png")
            .exists()
    );
}

#[actix_web::test]
async fn another_view_can_be_started_while_one_is_unfinished() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("3d", 2).await;
    backend.start_view(&session, "front").await;
    backend
        .capture_light(&session, "front", 0, Some((20, 20)))
        .await;

    backend.start_view(&session, "right").await;

    let status = backend.status(&session).await;
    assert_eq!(status["current_view"], "right");
    assert_eq!(
        view_status(&status, "front")["latest"]["step"],
        light(1, "off")
    );
    assert_error(
        backend
            .upload_light(&session, "front", 1, "off", png(None))
            .await,
        409,
    );
    // Starting it again makes a new attempt.
    backend.start_view(&session, "front").await;
    let status = backend.status(&session).await;
    assert_eq!(view_status(&status, "front")["latest"]["attempt"], 2);
    assert_eq!(
        view_status(&status, "front")["latest"]["step"],
        light(0, "off")
    );
}

#[actix_web::test]
async fn skipping_lights() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("2d", 5).await;
    let base = format!("/capture/sessions/{session}");
    backend.start_view(&session, "front").await;
    backend
        .capture_light(&session, "front", 0, Some((20, 20)))
        .await;

    // Before the off picture.
    let skipped = backend
        .act(&format!("{base}/views/front/lights/1/skip/"))
        .await;
    assert_eq!(
        skipped,
        json!({ "attempt": 1, "step": light(2, "off"), "lights_ready": true })
    );
    assert_eq!(lit(&backend.observer.last()), []);
    // A repeated request, after a lost response, doesn't skip another light.
    assert_error(
        backend
            .post(&format!("{base}/views/front/lights/1/skip/"))
            .await,
        409,
    );
    // Between the pictures.
    ok(
        "off",
        backend
            .upload_light(&session, "front", 2, "off", png(None))
            .await,
    );
    // Without ready lights.
    backend.act(&format!("{base}/views/front/aim/")).await;
    let skipped = backend
        .act(&format!("{base}/views/front/lights/2/skip/"))
        .await;
    assert_eq!(
        skipped,
        json!({ "attempt": 1, "step": light(3, "off"), "lights_ready": true })
    );
    backend
        .capture_light(&session, "front", 3, Some((100, 90)))
        .await;
    let skipped = backend
        .act(&format!("{base}/views/front/lights/4/skip/"))
        .await;
    assert_eq!(skipped["step"], reference_step());
    assert_error(
        backend
            .post(&format!("{base}/views/front/lights/4/skip/"))
            .await,
        409,
    );

    let status = backend.status(&session).await;
    assert_eq!(view_status(&status, "front")["latest"]["skipped"], 3);
    assert_eq!(view_status(&status, "front")["latest"]["detected"], 2);
    ok(
        "reference",
        backend.upload_reference(&session, "front", png(None)).await,
    );

    let csv = String::from_utf8(backend.view_csv(&session, "front").await).unwrap();
    let rows: Vec<&str> = csv.lines().collect();
    assert_eq!(rows.len(), 5);
    assert_eq!([rows[1], rows[2], rows[4]], ["0,0,0.0"; 3]);
    let detections = backend
        .read(&format!("{base}/views/front/detections/"))
        .await;
    for (index, skipped) in [false, true, true, false, true].into_iter().enumerate() {
        assert_eq!(detections["detections"][index]["skipped"], skipped);
        assert_eq!(detections["detections"][index]["detected"], !skipped);
    }
    backend.result_csv(&session).await;
    // No mark is drawn for a skipped light, which would sit in the corner.
    let (_, _, reference) = backend
        .bytes(&format!("{base}/views/front/reference/"))
        .await;
    let reference = image::load_from_memory(&reference).unwrap().into_rgb8();
    let corner = reference.get_pixel(20, 0);
    assert!(corner[0] < 60, "{corner:?}");
}

/// A picture with a bright reflection, and the light at `position` if it is on.
fn with_reflection(position: Option<(u32, u32)>) -> Vec<u8> {
    let mut picture = picture(position);
    for dx in 0..5 {
        for dy in 0..5 {
            picture.put_pixel(130 + dx, 20 + dy, image::Rgb([255, 255, 255]));
        }
    }
    encoded(&picture, ImageFormat::Png)
}

#[actix_web::test]
async fn retaking_the_pictures_of_a_light() {
    let dir = TestDir::new();
    let light_controller = MockLight::start().await;
    let backend = Backend::start_with(
        &dir,
        Options {
            lights: vec![light_controller.config()],
            ..Options::default()
        },
    )
    .await;
    let session = backend.create("2d", 3).await;
    let base = format!("/capture/sessions/{session}");
    let view = format!("{base}/views/front");
    let retake = |index: usize| format!("{view}/lights/{index}/retake/");
    // Nothing has been started.
    assert_error(backend.post(&retake(0)).await, 409);
    backend.start_view(&session, "front").await;
    backend
        .capture_light(&session, "front", 0, Some((20, 20)))
        .await;

    // Something changes after the off picture of light 1, so both are taken anew.
    ok(
        "off",
        backend
            .upload_light(&session, "front", 1, "off", png(None))
            .await,
    );
    let expected = json!({ "attempt": 1, "step": light(1, "off"), "lights_ready": true });
    assert_eq!(backend.act(&retake(1)).await, expected);
    assert_eq!(lit(&backend.observer.last()), []);
    // Repeating it, after a lost answer, is harmless, as is retaking before the off picture.
    assert_eq!(backend.act(&retake(1)).await, expected);
    let status = backend.status(&session).await;
    assert_eq!(
        view_status(&status, "front")["latest"]["step"],
        light(1, "off")
    );
    assert_eq!(view_status(&status, "front")["latest"]["detected"], 1);
    assert_eq!(view_status(&status, "front")["latest"]["skipped"], 0);
    // Another light, which is done or still to come, cannot be retaken.
    assert_error(backend.post(&retake(0)).await, 409);
    assert_error(backend.post(&retake(2)).await, 409);
    assert_error(backend.post(&retake(3)).await, 400);
    assert_error(
        backend
            .upload_light(&session, "front", 1, "on", png(None))
            .await,
        409,
    );
    ok(
        "off",
        backend
            .upload_light(&session, "front", 1, "off", with_reflection(None))
            .await,
    );
    // The new off picture is the one compared with: the reflection is not taken for the light.
    let on = ok(
        "on",
        backend
            .upload_light(&session, "front", 1, "on", with_reflection(Some((60, 30))))
            .await,
    );
    let (x, y) = found_at((60, 30));
    assert_eq!(
        (&on["detection"]["x"], &on["detection"]["y"]),
        (&json!(x), &json!(y))
    );

    // It needs no ready lights, and sets them.
    ok(
        "off",
        backend
            .upload_light(&session, "front", 2, "off", png(None))
            .await,
    );
    backend.act(&format!("{view}/aim/")).await;
    assert_eq!(backend.act(&retake(2)).await["lights_ready"], true);
    assert_eq!(lit(&backend.observer.last()), []);
    // Lights which fail are reported in the answer: the step has changed.
    ok(
        "off",
        backend
            .upload_light(&session, "front", 2, "off", png(None))
            .await,
    );
    light_controller.set(LightMode::Fail);
    let failed = backend.act(&retake(2)).await;
    assert_eq!(failed["step"], light(2, "off"));
    assert_eq!(failed["lights_ready"], false);
    assert!(failed["light_error"].is_string(), "{failed}");
    light_controller.set(LightMode::Accept);

    // An inactive session retakes nothing.
    backend.act(&format!("{base}/release/")).await;
    assert_error(backend.post(&retake(2)).await, 409);

    // The step is kept across a restart.
    backend.stop().await;
    let backend = Backend::start(&dir).await;
    backend.act(&format!("{base}/activate/")).await;
    assert_error(
        backend
            .upload_light(&session, "front", 2, "on", png(None))
            .await,
        409,
    );
    backend.act(&format!("{view}/sync/")).await;
    backend
        .capture_light(&session, "front", 2, Some((100, 90)))
        .await;
    // Neither the reference picture nor a complete view can be retaken.
    assert_error(backend.post(&retake(2)).await, 409);
    ok(
        "reference",
        backend.upload_reference(&session, "front", png(None)).await,
    );
    assert_error(backend.post(&retake(2)).await, 409);
    backend.result_csv(&session).await;
    light_controller.stop().await;
}

#[actix_web::test]
async fn changes_naming_another_attempt_are_refused() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("3d", 2).await;
    let base = format!("/capture/sessions/{session}");
    let view = format!("{base}/views/front");
    assert_eq!(backend.start_view(&session, "front").await["attempt"], 1);
    // Another client starts the view again.
    assert_eq!(backend.start_view(&session, "front").await["attempt"], 2);
    let sync = backend.act(&format!("{view}/sync/")).await;
    assert_eq!(sync["attempt"], 2);
    let before = files_under(&dir.session(&session));

    for attempt in [1, 3] {
        for path in [
            format!("{view}/lights/0/off/?attempt={attempt}"),
            format!("{view}/lights/0/skip/?attempt={attempt}"),
            format!("{view}/lights/0/retake/?attempt={attempt}"),
        ] {
            let reason = assert_error(backend.upload(&path, png(None)).await, 409);
            assert!(reason.contains("attempt 2 is"), "{reason}");
        }
    }
    for query in ["attempt=x", "attempt=-1", "attempt=", "attempt=1&attempt=2"] {
        for path in [
            "lights/0/off/",
            "lights/0/skip/",
            "lights/0/retake/",
            "reference/",
        ] {
            assert_error(
                backend
                    .upload(&format!("{view}/{path}?{query}"), png(None))
                    .await,
                400,
            );
        }
    }
    assert!(files_under(&dir.session(&session)) == before);

    let off = ok(
        "off",
        backend
            .upload(&format!("{view}/lights/0/off/?attempt=2"), png(None))
            .await,
    );
    assert_eq!(off["attempt"], 2);
    assert_error(
        backend
            .upload(&format!("{view}/lights/0/on/?attempt=1"), png(None))
            .await,
        409,
    );
    let retaken = backend
        .act(&format!("{view}/lights/0/retake/?attempt=2"))
        .await;
    assert_eq!(retaken["attempt"], 2);
    ok(
        "off",
        backend
            .upload(&format!("{view}/lights/0/off/?attempt=2"), png(None))
            .await,
    );
    let on = ok(
        "on",
        backend
            .upload(
                &format!("{view}/lights/0/on/?attempt=2"),
                png(Some((20, 20))),
            )
            .await,
    );
    assert_eq!(on["attempt"], 2);
    let skipped = backend
        .act(&format!("{view}/lights/1/skip/?attempt=2"))
        .await;
    assert_eq!(skipped["attempt"], 2);
    assert_error(
        backend
            .upload(&format!("{view}/reference/?attempt=1"), png(None))
            .await,
        409,
    );
    let done = ok(
        "reference",
        backend
            .upload(&format!("{view}/reference/?attempt=2"), png(None))
            .await,
    );
    assert_eq!(
        done,
        json!({ "attempt": 2, "step": complete_step(), "lights_ready": true })
    );
}

#[actix_web::test]
async fn sessions_survive_a_restart() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let lights = [Some((20, 20)), Some((60, 30)), Some((100, 90))];
    let session = backend.create("3d", 3).await;
    let base = format!("/capture/sessions/{session}");
    backend.capture_view(&session, "front", &lights).await;
    ok(
        "reject",
        backend
            .post_json(
                &format!("{base}/views/front/reject/"),
                json!({ "lights": [2] }),
            )
            .await,
    );
    backend.start_view(&session, "right").await;
    backend.capture_light(&session, "right", 0, lights[0]).await;
    ok(
        "off",
        backend
            .upload_light(&session, "right", 1, "off", png(None))
            .await,
    );
    let before = backend.status(&session).await;
    backend.stop().await;

    let backend = Backend::start(&dir).await;

    assert!(!backend.lights_reserved().await);
    let status = backend.status(&session).await;
    assert_eq!(status["active"], false);
    assert_eq!(status["lights_ready"], false);
    assert_eq!(status["current_view"], "right");
    assert_eq!(status["views"], before["views"]);
    assert_error(
        backend
            .upload_light(&session, "right", 1, "on", png(None))
            .await,
        409,
    );
    let detections = backend
        .read(&format!("{base}/views/front/detections/"))
        .await;
    assert_eq!(detections["detections"][2]["rejected"], true);

    backend.act(&format!("{base}/activate/")).await;
    assert_error(
        backend
            .upload_light(&session, "right", 1, "on", png(None))
            .await,
        409,
    );
    let synced = backend.act(&format!("{base}/views/right/sync/")).await;
    assert_eq!(synced["step"], light(1, "on"));
    assert_eq!(lit(&backend.observer.last()), [(1, ON)]);
    // The off picture taken before the restart is used.
    let on = ok(
        "on",
        backend
            .upload_light(&session, "right", 1, "on", png(lights[1]))
            .await,
    );
    assert_eq!(on["detection"]["x"], found_at(lights[1].unwrap()).0);
}

#[actix_web::test]
async fn an_idle_session_loses_the_lights() {
    let dir = TestDir::new();
    let backend = Backend::start_with(
        &dir,
        Options {
            idle_timeout: Some(Duration::from_millis(2500)),
            ..Options::default()
        },
    )
    .await;
    let session = backend.create("2d", 2).await;
    let base = format!("/capture/sessions/{session}");
    backend.start_view(&session, "front").await;

    // Every request of the session starts the timeout again.
    for _ in 0..10 {
        sleep(Duration::from_millis(300)).await;
        assert_eq!(backend.status(&session).await["active"], true);
    }
    // Requests which aren't about the session don't: the lights are lost while these keep coming.
    let since = Instant::now();
    while backend.lights_reserved().await {
        assert!(since.elapsed() < Duration::from_secs(20));
        sleep(Duration::from_millis(300)).await;
        backend.read("/capture/sessions/").await;
    }

    let status = backend.status(&session).await;
    assert_eq!(status["active"], false);
    assert_eq!(status["lights_ready"], false);
    assert_eq!(
        view_status(&status, "front")["latest"]["step"],
        light(0, "off")
    );
    assert_error(
        backend
            .upload_light(&session, "front", 0, "off", png(None))
            .await,
        409,
    );

    backend.act(&format!("{base}/activate/")).await;
    backend.act(&format!("{base}/views/front/sync/")).await;
    ok(
        "off",
        backend
            .upload_light(&session, "front", 0, "off", png(None))
            .await,
    );
    // And again, without any request.
    eventually(|| async { !backend.lights_reserved().await }).await;
}

#[actix_web::test]
async fn the_idle_timeout_waits_for_requests_in_progress() {
    let dir = TestDir::new();
    let mock = MockLight::start().await;
    let backend = Backend::start_with(
        &dir,
        Options {
            idle_timeout: Some(Duration::from_secs(2)),
            ..Options::held_light(&mock)
        },
    )
    .await;
    let session = backend.create("2d", 1).await;
    mock.set(LightMode::Hold);
    let sent = mock.count();

    let start = format!("/capture/sessions/{session}/views/front/start/");
    let (started, ()) = tokio::join!(backend.post(&start), async {
        mock.wait_for_more_than(sent).await;
        // Longer than the idle timeout.
        sleep(Duration::from_secs(3)).await;
        assert!(backend.lights_reserved().await);
        mock.set(LightMode::Accept);
    });

    ok("start", started);
    eventually(|| async { !backend.lights_reserved().await }).await;
    mock.stop().await;
}

/// With a clock which only moves when nothing else is to be done.
#[tokio::test(start_paused = true)]
async fn the_idle_timeout_starts_again_when_a_long_request_ends() {
    let lights = CombinedLightClient::builder()
        .with_observer(Observer::default())
        .build_combined();
    let controller = Controller::without_event_generators(lights, 1);
    let sessions = ActiveSession::new(Duration::from_secs(10), Default::default());
    let session = SessionId::parse("1").unwrap();
    sessions.activate(session.clone(), controller.reserve_lights().await.unwrap());

    let request = sessions.request(&session);
    tokio::time::sleep(Duration::from_secs(35)).await;
    assert!(controller.lights_reserved());
    drop(request);

    tokio::time::sleep(Duration::from_secs(9)).await;
    assert!(controller.lights_reserved());
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!controller.lights_reserved());
}

#[actix_web::test]
async fn only_one_session_is_active() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let first = backend.create("2d", 3).await;
    let lights = [Some((20, 20)), Some((60, 30)), Some((100, 90))];
    backend.capture_view(&first, "front", &lights).await;
    backend
        .act(&format!("/capture/sessions/{first}/release/"))
        .await;
    let second = backend.create("2d", 1).await;
    let (first_base, second_base) = (
        format!("/capture/sessions/{first}"),
        format!("/capture/sessions/{second}"),
    );

    let message = assert_error(
        backend
            .post_json(
                "/capture/sessions/",
                json!({ "kind": "2d", "light_count": 1 }),
            )
            .await,
        409,
    );
    assert!(message.contains(&second), "{message}");
    assert_error(backend.post(&format!("{first_base}/activate/")).await, 409);
    assert_error(backend.post(&format!("{first_base}/apply/")).await, 409);
    assert_error(backend.post("/animations/turn_off/").await, 409);
    assert_error(
        backend.post_json("/params/", json!({ "values": {} })).await,
        409,
    );
    // Releasing a session which doesn't hold the lights leaves the active one alone.
    backend.act(&format!("{first_base}/release/")).await;
    assert_eq!(backend.status(&second).await["active"], true);

    // Looking at and reviewing another session works, and doesn't touch the lights.
    let frames = backend.observer.count();
    backend.status(&first).await;
    backend
        .read(&format!("{first_base}/views/front/detections/"))
        .await;
    ok(
        "reject",
        backend
            .post_json(
                &format!("{first_base}/views/front/reject/"),
                json!({ "lights": [1] }),
            )
            .await,
    );
    backend.result_csv(&first).await;
    assert_eq!(backend.observer.count(), frames);
    assert_eq!(backend.status(&second).await["active"], true);
    let list = backend.read("/capture/sessions/").await;
    assert_eq!(list["sessions"][0]["id"], first.as_str());
    assert_eq!(list["sessions"][0]["state"], "inactive");
    assert_eq!(list["sessions"][1]["state"], "active");
    assert_eq!(list["sessions"][1]["complete"], false);

    // Deleting the active session releases the lights.
    backend.act(&format!("{second_base}/delete/")).await;
    assert!(!backend.lights_reserved().await);
    backend.act(&format!("{first_base}/activate/")).await;
    backend.act(&format!("{first_base}/activate/")).await;
    assert_eq!(backend.status(&first).await["active"], true);
}

#[actix_web::test]
async fn concurrent_requests_are_carried_out_one_at_a_time() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let body = || json!({ "kind": "2d", "light_count": 2 });
    let (a, b, c) = tokio::join!(
        backend.post_json("/capture/sessions/", body()),
        backend.post_json("/capture/sessions/", body()),
        backend.post_json("/capture/sessions/", body()),
    );
    let mut statuses = [a.0, b.0, c.0];
    statuses.sort();
    assert_eq!(statuses, [200, 409, 409]);
    let list = backend.read("/capture/sessions/").await;
    assert_eq!(list["sessions"].as_array().unwrap().len(), 1);
    let session = list["sessions"][0]["id"].as_str().unwrap().to_owned();

    backend.start_view(&session, "front").await;
    for step in ["off", "on"] {
        let upload = || backend.upload_light(&session, "front", 0, step, png(None));
        let (a, b, c) = tokio::join!(upload(), upload(), upload());
        let mut statuses = [a.0, b.0, c.0];
        statuses.sort();
        assert_eq!(statuses, [200, 409, 409], "{step}: {a:?} {b:?} {c:?}");
    }
    let status = backend.status(&session).await;
    assert_eq!(
        view_status(&status, "front")["latest"]["step"],
        light(1, "off")
    );

    // Rejections made at the same time all stick.
    backend.capture_light(&session, "front", 1, None).await;
    ok(
        "reference",
        backend.upload_reference(&session, "front", png(None)).await,
    );
    let path = format!("/capture/sessions/{session}/views/front/reject/");
    let (a, b) = tokio::join!(
        backend.post_json(&path, json!({ "lights": [0] })),
        backend.post_json(&path, json!({ "lights": [1] })),
    );
    assert_eq!((a.0, b.0), (200, 200));
    let status = backend.status(&session).await;
    assert_eq!(view_status(&status, "front")["completed"]["rejected"], 2);
}

#[actix_web::test]
async fn debug_images_are_kept_if_asked_for() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let created = ok(
        "create",
        backend
            .post_json(
                "/capture/sessions/",
                json!({ "kind": "2d", "light_count": 1, "debug_images": true }),
            )
            .await,
    );
    let session = created["id"].as_str().unwrap();
    backend.start_view(session, "front").await;

    backend
        .capture_light(session, "front", 0, Some((50, 50)))
        .await;

    for stage in rustmas_light_detection::DEBUG_STAGE_NAMES {
        let path = format!("/capture/sessions/{session}/views/front/lights/0/debug/{stage}/");
        let (status, content_type, bytes) = backend.bytes(&path).await;
        assert_eq!(
            (status, content_type.as_str()),
            (200, "image/jpeg"),
            "{stage}"
        );
        image::load_from_memory(&bytes).unwrap();
    }
}

#[actix_web::test]
async fn early_lights_uploads_flush_headers_and_handle_errors() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("2d", 2).await;
    backend.start_view(&session, "front").await;

    let client = reqwest::Client::new();
    let base = format!(
        "http://{}/capture/sessions/{session}/views/front",
        backend.address
    );

    // Pre-validation errors still return 415/422 before touching the lights.
    let bad = client
        .post(format!("{base}/lights/0/off/"))
        .header("X-Early-Lights", "1")
        .body(b"not a picture".to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 415);
    assert_eq!(backend.status(&session).await["lights_ready"], true);

    let mut truncated = jpeg(None);
    truncated.truncate(truncated.len() / 2);
    let bad = client
        .post(format!("{base}/lights/0/off/"))
        .header("X-Early-Lights", "1")
        .body(truncated)
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 422);
    assert_eq!(backend.status(&session).await["lights_ready"], true);

    // Valid off upload returns 200 OK with X-Lights-Ready: true and normal JSON body.
    let resp = client
        .post(format!("{base}/lights/0/off/"))
        .header("X-Early-Lights", "1")
        .body(jpeg(None))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(
        resp.headers()
            .get("x-lights-ready")
            .and_then(|v| v.to_str().ok()),
        Some("true")
    );
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["step"], light(0, "on"));
    assert_eq!(body["lights_ready"], true);

    // Valid on upload returns 200 OK with X-Lights-Ready: true and detection in body.
    let resp = client
        .post(format!("{base}/lights/0/on/"))
        .header("X-Early-Lights", "1")
        .body(jpeg(Some((50, 50))))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(
        resp.headers()
            .get("x-lights-ready")
            .and_then(|v| v.to_str().ok()),
        Some("true")
    );
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["step"], light(1, "off"));
    assert_eq!(body["lights_ready"], true);
    assert!(body["detection"]["confidence"].as_f64().unwrap() > 0.3);

    // Wrong resolution is caught before switching lights.
    let other_size = encoded(&image::RgbImage::new(8, 8), ImageFormat::Png);
    let bad = client
        .post(format!("{base}/lights/1/off/"))
        .header("X-Early-Lights", "1")
        .body(other_size)
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 422);
    assert_eq!(backend.status(&session).await["lights_ready"], true);
}
