//! Finding the lights again in the pictures of a capture, in the background.

use std::{fs, path::PathBuf};

use rustmas_light_detection::DETECTION_VERSION;
use serde_json::{Value, json};

use super::harness::*;

struct Capture<'a> {
    backend: &'a Backend,
    session: String,
    base: String,
    directory: PathBuf,
}

impl<'a> Capture<'a> {
    /// A capture of the tree which doesn't hold the lights.
    async fn tree(backend: &'a Backend, dir: &TestDir) -> Self {
        let session = backend.capture_tree().await;
        let capture = Self::of(backend, dir, session);
        capture.act("release").await;
        capture
    }

    fn of(backend: &'a Backend, dir: &TestDir, session: String) -> Self {
        Self {
            backend,
            base: format!("/capture/sessions/{session}"),
            directory: dir.session(&session),
            session,
        }
    }

    async fn act(&self, action: &str) -> Value {
        self.backend.act(&format!("{}/{action}/", self.base)).await
    }

    async fn change(&self, action: &str, body: Value) -> (u16, Value) {
        let path = format!("{}/{action}/", self.base);
        self.backend.post_json(&path, body).await
    }

    async fn read(&self, path: &str) -> Value {
        self.backend.read(&format!("{}/{path}", self.base)).await
    }

    async fn summary(&self) -> Value {
        let list = self.backend.read("/capture/sessions/").await;
        let sessions = list["sessions"].as_array().unwrap();
        let summary = sessions.iter().find(|s| s["id"] == *self.session);
        summary.unwrap().clone()
    }

    async fn start(&self) -> Value {
        let answer = self
            .change("recalculate", json!({ "from": "pictures" }))
            .await;
        ok("recalculate", answer)
    }

    /// Waits for the end, and returns the status.
    async fn ended(&self) -> Value {
        eventually(async || self.summary().await["recalculation"]["state"] != "running").await;
        self.read("").await
    }

    async fn recalculate(&self) -> Value {
        self.start().await;
        let status = self.ended().await;
        assert_eq!(status["recalculation"], Value::Null);
        status
    }

    async fn detection(&self, view: &str, light: usize) -> Value {
        self.read(&format!("views/{view}/detections/")).await["detections"][light].clone()
    }

    /// Replaces the on picture of a light.
    fn replace_picture(&self, view: &str, light: usize, content: &[u8]) {
        let path = format!("{view}/attempt-1/img/on/{light:03}.png");
        let path = self.directory.join(path);
        assert!(path.exists());
        fs::write(path, content).unwrap();
    }

    /// As if an older version had made it.
    fn make_old(&self) {
        let path = self.directory.join("session.json");
        let mut session: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        for attempts in session["views"].as_object_mut().unwrap().values_mut() {
            attempts[0]["detection_version"] = json!(null);
        }
        fs::write(path, session.to_string()).unwrap();
    }
}

#[actix_web::test]
async fn the_lights_are_found_again_in_the_background() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let capture = Capture::tree(&backend, &dir).await;
    let result = capture.read("result/").await;
    capture.act("apply").await;
    capture.make_old();
    assert_eq!(capture.summary().await["outdated"]["detections"], true);

    let pause = backend.capture.pause_processing().await;
    let started = capture.start().await;
    let running = json!({ "state": "running", "done": 0, "total": 4 * TREE_LIGHTS });
    assert_eq!(started["recalculation"], running);
    assert_eq!(capture.summary().await["recalculation"], running);
    // Reading works meanwhile.
    assert_eq!(capture.read("result/").await["points"], result["points"]);
    drop(pause);
    let status = capture.ended().await;

    assert_eq!(status["recalculation"], Value::Null);
    assert_eq!(
        status["outdated"],
        json!({ "detections": false, "positions": false })
    );
    let result = capture.read("result/").await;
    assert_eq!(result["versions"]["detections"]["left"], DETECTION_VERSION);
    // The same lights in the same places, so what is applied is still up to date.
    assert_eq!(status["usage"], "in_use");
    // Written next to the old ones.
    let attempt = capture.directory.join("front/attempt-1");
    assert_eq!(
        fs::read(attempt.join("front.csv")).unwrap(),
        fs::read(attempt.join("front-2.csv")).unwrap()
    );

    // Again, with a light which is somewhere else.
    let position = (30, 100);
    capture.replace_picture("front", 0, &png(Some(position)));
    let status = capture.recalculate().await;
    let detection = capture.detection("front", 0).await;
    let (x, y) = found_at(position);
    assert_eq!((&detection["x"], &detection["y"]), (&json!(x), &json!(y)));
    // It hadn't been rejected.
    assert_eq!(detection["to_check"], false);
    assert_eq!(status["usage"], "in_use_changed");
    assert_ne!(capture.read("result/").await["points"], result["points"]);
    assert!(attempt.join("front-3.csv").exists());
    // Survives a restart, and a view csv is the current one.
    let csv = backend.view_csv(&capture.session, "front").await;
    assert_eq!(csv, fs::read(attempt.join("front-3.csv")).unwrap());
    let session = capture.session.clone();
    backend.stop().await;
    let backend = Backend::start(&dir).await;
    let capture = Capture::of(&backend, &dir, session);
    assert_eq!(capture.detection("front", 0).await, detection);
    backend.stop().await;
}

#[actix_web::test]
async fn rejections_stay_for_lights_in_the_same_place() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let capture = Capture::tree(&backend, &dir).await;
    let reject = json!({ "lights": [0, 1, 2] });
    ok("reject", capture.change("views/front/reject", reject).await);
    let mark = json!({ "trunk": { "x": 80, "y": 60 } });
    ok("mark", capture.change("views/front/trunk", mark).await);
    let position = tree_view("front")[1].unwrap();
    capture.replace_picture("front", 1, &png(Some((position.0, position.1 + 20))));
    capture.replace_picture("front", 2, &png(None));

    let status = capture.recalculate().await;

    let front = &view_status(&status, "front")["completed"];
    assert_eq!(
        (&front["rejected"], &front["to_check"]),
        (&json!(1), &json!(1))
    );
    assert_eq!(capture.summary().await["to_check"], 1);
    let detections = capture.read("views/front/detections/").await;
    let state = |light: usize| {
        let detection = &detections["detections"][light];
        ["detected", "rejected", "to_check"].map(|field| detection[field] == true)
    };
    assert_eq!(state(0), [true, true, false]);
    assert_eq!(state(1), [true, false, true]);
    assert_eq!(state(2), [false, false, false]);
    assert_eq!(detections["trunk"], json!({ "x": 80, "y": 60 }));

    // Accepting it changes no position, as it counts already.
    let result = capture.read("result/").await;
    capture.act("apply").await;
    let restore = json!({ "lights": [1] });
    let answer = ok(
        "restore",
        capture.change("views/front/restore", restore).await,
    );
    assert_eq!(answer["detections"][1]["to_check"], false);
    let summary = capture.summary().await;
    assert_eq!(
        (&summary["to_check"], &summary["usage"]),
        (&json!(0), &json!("in_use"))
    );
    assert_eq!(capture.read("result/").await, result);

    // Rejecting it settles it too.
    capture.replace_picture("front", 0, &png(Some((20, 20))));
    let status = capture.recalculate().await;
    assert_eq!(view_status(&status, "front")["completed"]["to_check"], 1);
    let reject = json!({ "lights": [0] });
    let answer = ok("reject", capture.change("views/front/reject", reject).await);
    assert_eq!(answer["detections"][0]["to_check"], false);
    assert_eq!(answer["detections"][0]["rejected"], true);
    backend.stop().await;
}

#[actix_web::test]
async fn an_unreadable_picture_changes_nothing() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let capture = Capture::tree(&backend, &dir).await;
    capture.make_old();
    let good = fs::read(capture.directory.join("left/attempt-1/img/on/005.png")).unwrap();
    let small = encoded(&image::RgbImage::new(20, 20), image::ImageFormat::Png);
    let before = files_under(&capture.directory);

    for bad in [&b""[..], b"not a picture", &good[..good.len() / 2], &small] {
        capture.replace_picture("left", 5, bad);
        capture.start().await;
        let status = capture.ended().await;
        assert_eq!(status["recalculation"]["state"], "failed");
        let reason = status["recalculation"]["reason"].as_str().unwrap();
        let named = "the on picture of light 5 in the left view";
        assert!(reason.contains(named), "{reason}");
        assert_eq!(status["outdated"]["detections"], true);
        assert_eq!(
            capture.summary().await["recalculation"],
            status["recalculation"]
        );
        capture.replace_picture("left", 5, &good);
        assert!(files_under(&capture.directory) == before);
    }

    // It is told until the next one.
    capture.recalculate().await;
    assert_eq!(capture.summary().await["recalculation"], Value::Null);
    backend.stop().await;
}

#[actix_web::test]
async fn cancelling_changes_nothing() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let capture = Capture::tree(&backend, &dir).await;
    // None is going on, as when it has just finished.
    capture.act("recalculate/cancel").await;
    let before = files_under(&capture.directory);

    let pause = backend.capture.pause_processing().await;
    capture.start().await;
    let cancel = async { capture.act("recalculate/cancel").await };
    let resume = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        drop(pause);
    };
    let (status, ()) = tokio::join!(cancel, resume);

    assert_eq!(status["recalculation"], Value::Null);
    assert!(files_under(&capture.directory) == before);
    let unknown = backend
        .post("/capture/sessions/1/recalculate/cancel/")
        .await;
    assert_error(unknown, 404);
    // Another one can start.
    capture.recalculate().await;
    backend.stop().await;
}

#[actix_web::test]
async fn nothing_else_changes_a_capture_meanwhile() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let other = Capture::tree(&backend, &dir).await;
    let capture = Capture::tree(&backend, &dir).await;
    let pause = backend.capture.pause_processing().await;
    capture.start().await;

    for (action, body) in [
        ("details", json!({ "name": "a" })),
        ("offset", json!({ "x": 1.0, "y": 0.0, "z": 0.0 })),
        ("archive", json!(null)),
        ("unarchive", json!(null)),
        ("activate", json!(null)),
        ("apply", json!(null)),
        ("pictures/delete", json!(null)),
        ("recalculate", json!({ "from": "pictures" })),
        ("recalculate", json!({ "from": "detections" })),
        ("views/front/reject", json!({ "lights": [0] })),
        ("views/front/restore", json!({ "lights": [0] })),
        ("views/front/trunk", json!({ "trunk": null })),
        ("views/front/start", json!(null)),
    ] {
        let answer = capture.change(action, body).await;
        assert_eq!(answer.0, 409, "{action}: {}", answer.1);
    }
    // Only one at a time, but others can be changed.
    let second = json!({ "from": "pictures" });
    let message = assert_error(other.change("recalculate", second).await, 409);
    assert!(message.contains(&capture.session), "{message}");
    ok(
        "name",
        other.change("details", json!({ "name": "a" })).await,
    );
    other.act("apply").await;

    // Deleting it stops that first.
    let delete = async { capture.act("delete").await };
    let resume = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        drop(pause);
    };
    tokio::join!(delete, resume);
    assert!(!capture.directory.exists());
    other.recalculate().await;

    // But not one which stays, as it is in use.
    let pause = backend.capture.pause_processing().await;
    other.start().await;
    assert_error(backend.post(&format!("{}/delete/", other.base)).await, 409);
    assert_eq!(other.summary().await["recalculation"]["state"], "running");
    drop(pause);
    assert_eq!(other.ended().await["recalculation"], Value::Null);
    backend.stop().await;
}

#[actix_web::test]
async fn some_captures_cannot_be_recalculated() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let from_pictures = || json!({ "from": "pictures" });
    // It holds the lights, then it is not complete.
    let session = backend.create("2d", 1).await;
    let incomplete = Capture::of(&backend, &dir, session);
    assert_error(incomplete.change("recalculate", from_pictures()).await, 409);
    incomplete.act("release").await;
    let answer = incomplete.change("recalculate", from_pictures()).await;
    assert_eq!(answer.1["code"], "missing_views");
    assert_error(answer, 422);
    // A refusal is not a failure to tell about.
    assert_eq!(incomplete.summary().await["recalculation"], Value::Null);

    let capture = Capture::tree(&backend, &dir).await;
    capture.act("archive").await;
    assert_error(capture.change("recalculate", from_pictures()).await, 409);
    capture.act("unarchive").await;
    capture.act("pictures/delete").await;
    let message = assert_error(capture.change("recalculate", from_pictures()).await, 409);
    assert!(message.contains("no pictures"), "{message}");
    backend.stop().await;
}

#[actix_web::test]
async fn views_without_pictures_and_skipped_lights_stay() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let capture = Capture::tree(&backend, &dir).await;
    capture.act("pictures/delete").await;
    capture.act("activate").await;
    // The front once more, without light 2.
    backend.start_view(&capture.session, "front").await;
    let positions = tree_view("front");
    for (light, position) in positions.iter().enumerate() {
        match light {
            2 => drop(capture.act("views/front/lights/2/skip").await),
            _ => {
                backend
                    .capture_light(&capture.session, "front", light, *position)
                    .await;
            }
        }
    }
    let reference = backend
        .upload_reference(&capture.session, "front", png(None))
        .await;
    ok("reference", reference);
    capture.act("release").await;
    let right = capture.read("views/right/detections/").await;

    let pause = backend.capture.pause_processing().await;
    let status = capture.start().await;
    assert_eq!(status["recalculation"]["total"], TREE_LIGHTS - 1);
    drop(pause);
    capture.ended().await;

    let skipped = capture.detection("front", 2).await;
    assert_eq!(
        (&skipped["skipped"], &skipped["detected"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(capture.read("views/right/detections/").await, right);
    assert!(
        !capture
            .directory
            .join("right/attempt-1/right-2.csv")
            .exists()
    );
    assert!(
        capture
            .directory
            .join("front/attempt-2/front-2.csv")
            .exists()
    );
    backend.stop().await;
}

/// What a crash leaves: some new debug images, or also the new measurements.
#[actix_web::test]
async fn a_crash_changes_nothing() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let request = json!({ "kind": "2d", "light_count": 3, "debug_images": true });
    let status = ok(
        "create",
        backend.post_json("/capture/sessions/", request).await,
    );
    let session = status["id"].as_str().unwrap().to_owned();
    let lights = [Some((20, 20)), Some((90, 40)), Some((60, 90))];
    backend.capture_view(&session, "front", &lights).await;
    backend.stop().await;
    let backend = Backend::start(&dir).await;
    let capture = Capture::of(&backend, &dir, session.clone());
    let attempt = capture.directory.join("front/attempt-1");
    let detections = capture.read("views/front/detections/").await;
    let stage = "views/front/lights/1/debug/3_diff/";
    let picture = async |backend: &Backend| {
        let path = format!("/capture/sessions/{session}/{stage}");
        backend.bytes(&path).await.2
    };
    let before = picture(&backend).await;

    // Stopped while one is going on.
    let pause = backend.capture.pause_processing().await;
    capture.start().await;
    fs::create_dir_all(attempt.join("debug-2/001")).unwrap();
    fs::write(attempt.join("debug-2/001/3_diff.jpg"), "new").unwrap();
    fs::write(attempt.join("front-2.csv"), "0,0,0\n").unwrap();
    let after_crash = Backend::start(&dir).await;
    let capture = Capture::of(&after_crash, &dir, session.clone());
    assert_eq!(capture.summary().await["recalculation"], Value::Null);
    assert_eq!(capture.read("views/front/detections/").await, detections);
    assert_eq!(picture(&after_crash).await, before);

    // The next one doesn't mistake any of that for its own.
    capture.replace_picture("front", 1, &png(Some((30, 100))));
    capture.recalculate().await;
    assert_ne!(
        capture.detection("front", 1).await,
        detections["detections"][1]
    );
    assert_ne!(picture(&after_crash).await, before);
    let mut names: Vec<_> = fs::read_dir(&attempt)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    // The earlier measurements are kept, the earlier debug images aren't.
    assert_eq!(
        names,
        [
            "debug-3",
            "front-2.csv",
            "front-3.csv",
            "front.csv",
            "img",
            "reference_raw.png"
        ]
    );
    assert_eq!(files_under(&attempt.join("debug-3")).len(), 15);

    // Deleting the pictures finds those too.
    capture.act("pictures/delete").await;
    assert!(!attempt.join("debug-3").exists());
    drop(pause);
    after_crash.stop().await;
    backend.stop().await;
}

#[actix_web::test]
async fn damaged_names_of_measurements_are_not_followed() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let capture = Capture::tree(&backend, &dir).await;
    let path = capture.directory.join("session.json");
    let content: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for name in [
        "../../front.csv",
        "front-02.csv",
        "left-2.csv",
        "front-x.csv",
        "",
    ] {
        let mut content = content.clone();
        content["views"]["front"][0]["csv"] = json!(name);
        fs::write(&path, content.to_string()).unwrap();
        assert_eq!(capture.summary().await["state"], "damaged", "{name}");
    }
    backend.stop().await;
}
