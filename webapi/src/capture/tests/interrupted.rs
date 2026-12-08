//! Changes are carried out completely, and nothing gets in between their parts, whatever the
//! clients do.

use std::{fs, time::Duration};

use serde_json::json;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::sleep,
};

use super::harness::*;

/// Sends a POST and resets the connection without waiting for the answer.
///
/// An earlier request on the same connection, whose answer is awaited, makes sure that the server
/// has received the POST by then.
async fn post_and_disconnect(backend: &Backend, path: &str, body: &str) {
    let mut stream = TcpStream::connect(backend.address).await.unwrap();
    let requests = format!(
        "GET /visualizer/points/ HTTP/1.1\r\nHost: test\r\n\r\n\
         POST {path} HTTP/1.1\r\nHost: test\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(requests.as_bytes()).await.unwrap();
    let mut answer = [0; 12];
    stream.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer, b"HTTP/1.1 200");
    // For the server to take the POST up.
    sleep(Duration::from_millis(300)).await;
    // Closes with a reset instead of an orderly end.
    stream.set_linger(Some(Duration::ZERO)).unwrap();
    drop(stream);
    // For the server to notice.
    sleep(Duration::from_millis(300)).await;
}

#[actix_web::test]
async fn creating_a_session_is_finished_after_the_client_disconnects() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    // The request has to wait for this.
    let controller = backend.controller.lock().await;
    let body = json!({ "kind": "2d", "light_count": 1 }).to_string();
    post_and_disconnect(&backend, "/capture/sessions/", &body).await;
    drop(controller);

    eventually(|| async {
        backend.read("/capture/sessions/").await["sessions"][0]["state"] == "active"
    })
    .await;
}

#[actix_web::test]
async fn applying_is_finished_after_the_client_disconnects() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let result = backend.result_csv(&session).await;
    let controller = backend.controller.lock().await;
    post_and_disconnect(&backend, &format!("/capture/sessions/{session}/apply/"), "").await;
    assert_eq!(backend.points.current().len(), 3);
    drop(controller);

    eventually(|| async { backend.points.current().len() == TREE_LIGHTS }).await;
    assert_eq!(fs::read(dir.points_file()).unwrap(), result);
    eventually(|| async { !backend.lights_reserved().await }).await;
}

#[actix_web::test]
async fn centering_is_finished_after_the_client_disconnects() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let controller = backend.controller.lock().await;
    let body = json!({ "x": 1, "y": 0, "z": 0 }).to_string();
    post_and_disconnect(&backend, "/points/center/", &body).await;
    assert_eq!(backend.points.current()[0], (0.5, 0.0, 0.0));
    drop(controller);

    eventually(|| async { backend.points.current()[0] == (-0.5, 0.0, 0.0) }).await;
}

#[actix_web::test]
async fn skipping_is_finished_after_the_client_disconnects() {
    let dir = TestDir::new();
    let mock = MockLight::start().await;
    let backend = Backend::start_with(&dir, Options::held_light(&mock)).await;
    let session = backend.create("2d", 2).await;
    backend.start_view(&session, "front").await;
    mock.set(LightMode::Hold);
    let sent = mock.count();

    let mut stream = TcpStream::connect(backend.address).await.unwrap();
    let request = format!(
        "POST /capture/sessions/{session}/views/front/lights/0/skip/ HTTP/1.1\r\n\
         Host: test\r\nContent-Length: 0\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    // The lights are being set for the next step.
    mock.wait_for_more_than(sent).await;
    stream.set_linger(Some(Duration::ZERO)).unwrap();
    drop(stream);
    sleep(Duration::from_millis(300)).await;
    let status = backend.status(&session).await;
    assert_eq!(
        view_status(&status, "front")["latest"]["step"],
        light(1, "off")
    );
    assert_eq!(status["lights_ready"], false);

    mock.set(LightMode::Accept);
    eventually(|| async { backend.status(&session).await["lights_ready"] == true }).await;
    mock.stop().await;
}

#[actix_web::test]
async fn nothing_happens_between_releasing_the_lights_and_replacing_the_points() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    // Waits for the lock of the controller all the time, and gets it as soon as it is given up.
    // Returns the number of points when the lights have been released.
    let controller = backend.controller.clone();
    let observed = actix_web::rt::spawn(async move {
        loop {
            let controller = controller.lock().await;
            if !controller.lights_reserved() {
                return controller.point_count();
            }
        }
    });

    backend
        .act(&format!("/capture/sessions/{session}/apply/"))
        .await;

    assert_eq!(observed.await.unwrap(), TREE_LIGHTS);
}
