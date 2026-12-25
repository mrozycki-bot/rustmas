//! Drawing marked pictures on request, and deleting the pictures of a capture.

use std::{fs, path::Path};

use serde_json::{Value, json};

use super::harness::*;

fn change_json(path: &Path, change: impl FnOnce(&mut Value)) {
    let mut content: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    change(&mut content);
    fs::write(path, content.to_string()).unwrap();
}

/// The names of all files of a session which are pictures.
fn pictures(dir: &TestDir, session: &str) -> Vec<String> {
    files_under(&dir.session(session))
        .into_iter()
        .map(|(path, _)| path.to_string_lossy().into_owned())
        .filter(|path| path.ends_with(".png") || path.ends_with(".jpg"))
        .collect()
}

async fn summary(backend: &Backend, session: &str) -> Value {
    let list = backend.read("/capture/sessions/").await;
    let sessions = list["sessions"].as_array().unwrap();
    let summary = sessions.iter().find(|s| s["id"] == session);
    summary.unwrap().clone()
}

/// A complete capture which doesn't hold the lights, with its path.
async fn captured(backend: &Backend) -> (String, String) {
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    backend.act(&format!("{base}/release/")).await;
    (session, base)
}

#[actix_web::test]
async fn marks_are_drawn_from_the_measurements() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let (session, base) = captured(&backend).await;
    let view = format!("{base}/views/front");
    let marked = format!("{view}/lights/0/marked/");
    let directory = dir.session(&session).join("front/attempt-1");
    assert!(!directory.join("img/marked").exists());
    assert!(!directory.join("reference.jpg").exists());
    let (_, _, before) = backend.bytes(&marked).await;
    let (_, _, reference) = backend.bytes(&format!("{view}/reference/")).await;

    // Ones stored by earlier versions are ignored.
    fs::create_dir(directory.join("img/marked")).unwrap();
    fs::write(directory.join("img/marked/000.jpg"), "old").unwrap();
    fs::write(directory.join("reference.jpg"), "old").unwrap();
    assert_eq!(backend.bytes(&marked).await.2, before);
    assert_eq!(
        backend.bytes(&format!("{view}/reference/")).await.2,
        reference
    );

    // As if the light had been found somewhere else by a recalculation.
    let csv = directory.join("front.csv");
    let mut rows = rustmas_light_detection::read_view(fs::read(&csv).unwrap().as_slice()).unwrap();
    rows[0].inner = (40, 60);
    rows[0].confidence = 1.0;
    let mut content = Vec::new();
    rustmas_light_detection::write_view(&mut content, &rows).unwrap();
    fs::write(&csv, content).unwrap();
    let (_, _, after) = backend.bytes(&marked).await;
    let after = image::load_from_memory(&after).unwrap().into_rgb8();
    let ring = after.get_pixel(60, 60);
    assert!(ring[1] > 180 && ring[0] < 90, "{ring:?}");
    assert_ne!(
        backend.bytes(&format!("{view}/reference/")).await.2,
        reference
    );
    backend.stop().await;
}

#[actix_web::test]
async fn skipped_and_unmeasured_lights_have_no_marked_picture() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("2d", 3).await;
    backend.start_view(&session, "front").await;
    let view = format!("/capture/sessions/{session}/views/front");
    backend
        .capture_light(&session, "front", 0, Some((20, 20)))
        .await;
    backend.act(&format!("{view}/lights/1/skip/")).await;

    assert_eq!(
        backend.bytes(&format!("{view}/lights/0/marked/")).await.0,
        200
    );
    for path in ["lights/1/marked/", "lights/2/marked/", "reference/"] {
        assert_error(backend.get(&format!("{view}/{path}")).await, 404);
    }
    backend.stop().await;
}

#[actix_web::test]
async fn pictures_of_a_named_attempt_can_be_cached() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let (_, base) = captured(&backend).await;
    let cached = async |path: &str| {
        let url = format!("http://{}{base}/views/front/{path}", backend.address);
        let response = reqwest::get(url).await.unwrap();
        response
            .headers()
            .get("cache-control")
            .map(|value| value.to_str().unwrap().to_owned())
    };
    for path in ["lights/0/off/", "lights/0/on/", "reference/raw/"] {
        assert_eq!(cached(path).await, None, "{path}");
        assert_eq!(
            cached(&format!("{path}?attempt=1")).await.as_deref(),
            Some("private, max-age=86400"),
            "{path}"
        );
        assert_eq!(cached(&format!("{path}?attempt=7")).await, None, "{path}");
    }
    for path in ["lights/0/marked/?attempt=1", "reference/?attempt=1"] {
        assert_eq!(cached(path).await, None, "{path}");
    }
    backend.stop().await;
}

#[actix_web::test]
async fn deleting_the_pictures_keeps_everything_else() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    let delete = format!("{base}/pictures/delete/");
    // It holds the lights.
    assert_error(backend.post(&delete).await, 409);
    backend.act(&format!("{base}/release/")).await;
    backend.act(&format!("{base}/archive/")).await;
    assert_error(backend.post(&delete).await, 409);
    backend.act(&format!("{base}/unarchive/")).await;
    for (action, body) in [
        ("details", json!({ "name": "Tree" })),
        ("views/front/reject", json!({ "lights": [2] })),
        ("views/front/trunk", json!({ "trunk": { "x": 60, "y": 9 } })),
    ] {
        let path = format!("{base}/{action}/");
        ok(action, backend.post_json(&path, body).await);
    }
    let detections = backend
        .read(&format!("{base}/views/front/detections/"))
        .await;
    let result = backend.read(&format!("{base}/result/")).await;
    let csv = backend.view_csv(&session, "front").await;
    let before = summary(&backend, &session).await;
    assert_eq!(before["pictures"], true);

    // Out of date, so they have to be computed first.
    fs::remove_file(dir.session(&session).join("positions.json")).unwrap();
    // An answer may get lost.
    for _ in 0..2 {
        let status = ok("delete", backend.post(&delete).await);
        assert_eq!(status["pictures"], false);
        assert_eq!(status["name"], "Tree");
        for view in status["views"].as_array().unwrap() {
            assert_eq!(view["completed"]["pictures"], false);
        }
    }

    assert_eq!(pictures(&dir, &session), Vec::<String>::new());
    let after = summary(&backend, &session).await;
    assert_eq!(after["pictures"], false);
    assert_eq!(after["complete"], true);
    assert!(after["size_bytes"].as_u64() < before["size_bytes"].as_u64());
    for path in [
        "lights/0/off/",
        "lights/0/marked/",
        "reference/",
        "reference/raw/",
    ] {
        assert_error(
            backend.get(&format!("{base}/views/front/{path}")).await,
            404,
        );
    }
    let read = async |path: &str| backend.read(&format!("{base}/{path}")).await;
    assert_eq!(read("views/front/detections/").await, detections);
    assert_eq!(read("result/").await, result);
    assert_eq!(backend.view_csv(&session, "front").await, csv);

    // Detections can be rejected and restored still, and the trunk marked.
    let path = format!("{base}/views/front/restore/");
    let restored = backend.post_json(&path, json!({ "lights": [2] })).await;
    assert_eq!(ok("restore", restored)["detections"][2]["rejected"], false);
    assert_ne!(read("result/").await, result);
    let path = format!("{base}/views/front/reject/");
    ok(
        "reject",
        backend.post_json(&path, json!({ "lights": [2] })).await,
    );
    assert_eq!(read("result/").await, result);
    let path = format!("{base}/recalculate/");
    let recalculated = backend
        .post_json(&path, json!({ "from": "detections" }))
        .await;
    ok("recalculate", recalculated);
    assert_eq!(read("result/").await, result);
    backend.stop().await;
}

#[actix_web::test]
async fn only_complete_captures_can_lose_their_pictures() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("2d", 1).await;
    let base = format!("/capture/sessions/{session}");
    assert_eq!(summary(&backend, &session).await["pictures"], true);
    backend.start_view(&session, "front").await;
    backend
        .capture_light(&session, "front", 0, Some((20, 20)))
        .await;
    backend.act(&format!("{base}/release/")).await;
    let before = pictures(&dir, &session);

    let error = backend.post(&format!("{base}/pictures/delete/")).await;
    assert_error(error, 422);

    assert_eq!(pictures(&dir, &session), before);
    assert_eq!(before.len(), 2);
    backend.stop().await;
}

#[actix_web::test]
async fn a_view_can_be_captured_again_without_the_old_pictures() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let lights = [Some((20, 20)), Some((90, 40)), Some((60, 90))];
    let session = backend.create("2d", 3).await;
    let base = format!("/capture/sessions/{session}");
    backend.capture_view(&session, "front", &lights).await;
    // A redo which is not finished goes with the pictures.
    backend.start_view(&session, "front").await;
    backend.capture_light(&session, "front", 0, lights[1]).await;
    backend.act(&format!("{base}/release/")).await;

    let status = ok(
        "delete",
        backend.post(&format!("{base}/pictures/delete/")).await,
    );

    let front = view_status(&status, "front");
    assert_eq!(front["latest"], front["completed"]);
    assert_eq!(front["latest"]["attempt"], 1);
    assert!(!dir.session(&session).join("front/attempt-2").exists());
    assert_eq!(pictures(&dir, &session), Vec::<String>::new());

    backend.act(&format!("{base}/activate/")).await;
    backend.capture_view(&session, "front", &lights).await;
    let status = backend.status(&session).await;
    let front = view_status(&status, "front");
    assert_eq!(front["completed"]["attempt"], 2);
    assert_eq!(front["completed"]["pictures"], true);
    assert_eq!(status["pictures"], true);
    assert_eq!(summary(&backend, &session).await["pictures"], true);
    assert_eq!(pictures(&dir, &session).len(), 7);
    let (status, ..) = backend
        .bytes(&format!("{base}/views/front/lights/0/marked/"))
        .await;
    assert_eq!(status, 200);
    backend.stop().await;
}

/// Before and after each step of deleting the pictures, as a crash can leave them.
#[actix_web::test]
async fn an_interrupted_deletion_never_claims_pictures_which_are_gone() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let (session, base) = captured(&backend).await;
    let result = backend.read(&format!("{base}/result/")).await;
    let directory = dir.session(&session);
    let file = directory.join("session.json");
    let all = pictures(&dir, &session);
    let picture = format!("{base}/views/front/lights/0/off/");
    let delete = format!("{base}/pictures/delete/");

    // If the positions cannot be stored, nothing happens.
    let positions = directory.join("positions.json");
    fs::remove_file(&positions).unwrap();
    fs::create_dir(&positions).unwrap();
    assert_error(backend.post(&delete).await, 500);
    assert_eq!(pictures(&dir, &session), all);
    assert_eq!(backend.status(&session).await["pictures"], true);
    assert_eq!(backend.bytes(&picture).await.0, 200);
    fs::remove_dir(&positions).unwrap();

    // The positions are stored, and an unfinished redo is forgotten, but its files are there.
    backend.read(&format!("{base}/result/")).await;
    let forgotten = directory.join("front/attempt-2/img/off");
    fs::create_dir_all(&forgotten).unwrap();
    fs::write(forgotten.join("000.png"), "picture").unwrap();
    backend.stop().await;
    let backend = Backend::start(&dir).await;
    assert_eq!(backend.status(&session).await["pictures"], true);
    assert_eq!(backend.bytes(&picture).await.0, 200);

    // The session says that they are deleted, but none, or only some, are.
    let copy = dir.0.join("copy");
    copy_directory(&directory, &copy);
    for some_are_gone in [false, true] {
        fs::remove_dir_all(&directory).unwrap();
        copy_directory(&copy, &directory);
        if some_are_gone {
            fs::remove_dir_all(directory.join("front/attempt-1/img/on")).unwrap();
            fs::remove_dir_all(directory.join("right/attempt-1/img")).unwrap();
        }
        change_json(&file, |session| {
            for attempts in session["views"].as_object_mut().unwrap().values_mut() {
                attempts[0]["pictures_deleted"] = json!(true);
            }
        });
        // Only looking at the session removes the rest.
        assert_eq!(summary(&backend, &session).await["pictures"], false);
        assert_eq!(
            pictures(&dir, &session).len(),
            1,
            "of the forgotten attempt"
        );
        assert_error(backend.get(&picture).await, 404);
        assert_eq!(backend.read(&format!("{base}/result/")).await, result);
    }

    // Doing it again also removes what is left of the forgotten attempt.
    backend.act(&delete).await;
    assert_eq!(pictures(&dir, &session), Vec::<String>::new());
    assert_eq!(backend.read(&format!("{base}/result/")).await, result);
    backend.stop().await;
}

fn copy_directory(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_directory(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}
