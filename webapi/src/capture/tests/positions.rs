//! Storing the computed positions, and the versions of the algorithms.

use std::{fs, path::PathBuf};

use rustmas_light_detection::{DETECTION_VERSION, POSITIONS_VERSION};
use serde_json::{Value, json};

use super::harness::*;

/// `session.json` or `positions.json` of a session.
struct JsonFile(PathBuf);

impl JsonFile {
    fn session(dir: &TestDir, session: &str) -> Self {
        Self(dir.session(session).join("session.json"))
    }

    fn positions(dir: &TestDir, session: &str) -> Self {
        Self(dir.session(session).join("positions.json"))
    }

    fn read(&self) -> Value {
        serde_json::from_slice(&fs::read(&self.0).unwrap()).unwrap()
    }

    fn change(&self, change: impl FnOnce(&mut Value)) {
        let mut content = self.read();
        change(&mut content);
        fs::write(&self.0, content.to_string()).unwrap();
    }

    /// Changes the stored positions, so that they can be told from computed ones.
    fn mark(&self) {
        self.change(|positions| positions["points"][0] = json!([7.0, 7.0, 7.0]));
    }
}

async fn first_point(backend: &Backend, session: &str) -> Value {
    let path = format!("/capture/sessions/{session}/result/");
    backend.read(&path).await["points"][0].clone()
}

fn marked() -> Value {
    json!([7.0, 7.0, 7.0])
}

async fn recalculate(backend: &Backend, session: &str) -> (u16, Value) {
    let path = format!("/capture/sessions/{session}/recalculate/");
    backend
        .post_json(&path, json!({ "from": "detections" }))
        .await
}

#[actix_web::test]
async fn thirty_rejections_cause_one_computation() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    let positions = JsonFile::positions(&dir, &session);
    // Nothing is computed before anyone asks for it.
    assert!(!positions.0.exists());
    let original = first_point(&backend, &session).await;
    // Every completed view has changed the inputs.
    assert_eq!(positions.read()["inputs_revision"], 4);
    assert_eq!(positions.read()["positions_version"], POSITIONS_VERSION);
    positions.mark();

    for i in 0..15 {
        for action in ["reject", "restore"] {
            let path = format!("{base}/views/back/{action}/");
            let body = json!({ "lights": [i % TREE_LIGHTS] });
            ok(action, backend.post_json(&path, body).await);
        }
    }

    assert_eq!(positions.read()["points"][0], marked());
    assert_eq!(positions.read()["inputs_revision"], 4);
    assert_eq!(first_point(&backend, &session).await, original);
    assert_eq!(positions.read()["inputs_revision"], 34);
    // The next read computes nothing, nor does applying, nor a request which changes nothing.
    positions.mark();
    let path = format!("{base}/views/back/restore/");
    ok(
        "restore",
        backend.post_json(&path, json!({ "lights": [1] })).await,
    );
    assert_eq!(first_point(&backend, &session).await, marked());
    backend.act(&format!("{base}/apply/")).await;
    assert_eq!(backend.points.current()[0], (7.0, 7.0, 7.0));
}

#[actix_web::test]
async fn a_mark_on_the_trunk_and_a_redone_view_change_the_inputs() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let positions = JsonFile::positions(&dir, &session);
    let original = first_point(&backend, &session).await;

    positions.mark();
    let path = format!("/capture/sessions/{session}/views/front/trunk/");
    for trunk in [json!({ "x": 90, "y": 60 }), Value::Null] {
        let body = json!({ "trunk": trunk });
        ok("trunk", backend.post_json(&path, body).await);
    }
    assert_eq!(first_point(&backend, &session).await, original);

    // An unfinished view changes nothing, a finished one does.
    positions.mark();
    backend.start_view(&session, "back").await;
    backend.capture_light(&session, "back", 0, None).await;
    assert_eq!(first_point(&backend, &session).await, marked());
    backend
        .capture_view(&session, "back", &tree_view("back"))
        .await;
    assert_eq!(first_point(&backend, &session).await, original);
}

#[actix_web::test]
async fn a_crash_between_writing_the_session_and_the_positions_does_no_harm() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    first_point(&backend, &session).await;
    let positions = JsonFile::positions(&dir, &session);
    let before = fs::read(&positions.0).unwrap();
    let path = format!("{base}/views/back/reject/");
    ok(
        "reject",
        backend.post_json(&path, json!({ "lights": [4] })).await,
    );
    let rejected = backend.result_csv(&session).await;
    backend.stop().await;

    // The session has the rejection, but the positions are the earlier ones, damaged or gone.
    let damages: [Option<&[u8]>; 4] = [Some(&before), Some(b""), Some(b"{\"points\": []}"), None];
    for damage in damages {
        match damage {
            Some(content) => fs::write(&positions.0, content).unwrap(),
            None => fs::remove_file(&positions.0).unwrap(),
        }
        let backend = Backend::start(&dir).await;
        assert_eq!(backend.result_csv(&session).await, rejected);
        assert_eq!(positions.read()["inputs_revision"], 5);
        backend.stop().await;
    }

    // Of the right revision, but with too few lights.
    positions.change(|positions| positions["points"] = json!([null]));
    let backend = Backend::start(&dir).await;
    assert_eq!(backend.result_csv(&session).await, rejected);
}

#[actix_web::test]
async fn a_session_of_an_earlier_backend_loads_and_is_outdated() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    let original = backend.result_csv(&session).await;
    backend.act(&format!("{base}/release/")).await;
    fs::remove_file(dir.session(&session).join("positions.json")).unwrap();
    JsonFile::session(&dir, &session).change(|session| {
        session.as_object_mut().unwrap().remove("inputs_revision");
        for view in VIEWS {
            let attempt = &mut session["views"][view][0];
            attempt.as_object_mut().unwrap().remove("detection_version");
        }
    });
    let outdated = || async {
        let list = backend.read("/capture/sessions/").await;
        let status = backend.status(&session).await;
        assert_eq!(list["sessions"][0]["outdated"], status["outdated"]);
        for view in VIEWS {
            let completed = &view_status(&status, view)["completed"];
            assert_eq!(completed["outdated"], status["outdated"]["detections"]);
        }
        status["outdated"].clone()
    };

    // Positions which have never been computed are not outdated.
    let detections_only = json!({ "detections": true, "positions": false });
    assert_eq!(outdated().await, detections_only);
    assert_eq!(backend.result_csv(&session).await, original);
    assert_eq!(outdated().await, detections_only);
    let result = backend.read(&format!("{base}/result/")).await;
    assert_eq!(result["versions"]["detections"]["front"], Value::Null);
    assert_eq!(result["versions"]["positions"], POSITIONS_VERSION);

    // Both are the latest once the versions are known.
    JsonFile::session(&dir, &session).change(|session| {
        for view in VIEWS {
            session["views"][view][0]["detection_version"] = json!(DETECTION_VERSION);
        }
    });
    let latest = json!({ "detections": false, "positions": false });
    assert_eq!(outdated().await, latest);
}

#[actix_web::test]
async fn a_newer_algorithm_changes_the_positions_only_on_request() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    let original = first_point(&backend, &session).await;
    let positions = JsonFile::positions(&dir, &session);
    positions.mark();
    positions.change(|positions| positions["positions_version"] = json!(0));

    assert_eq!(first_point(&backend, &session).await, marked());
    let status = backend.status(&session).await;
    let expected = json!({ "detections": false, "positions": true });
    assert_eq!(status["outdated"], expected);

    // Not while it holds the lights.
    assert_error(recalculate(&backend, &session).await, 409);
    backend.act(&format!("{base}/release/")).await;
    let path = format!("{base}/recalculate/");
    for body in [json!({}), json!({ "from": "nowhere" })] {
        assert_error(backend.post_json(&path, body).await, 400);
    }
    assert_eq!(first_point(&backend, &session).await, marked());

    let status = ok("recalculate", recalculate(&backend, &session).await);
    assert_eq!(status["outdated"]["positions"], false);
    assert_eq!(first_point(&backend, &session).await, original);
    assert_eq!(positions.read()["positions_version"], POSITIONS_VERSION);

    // With the current rejections, and failing like the result.
    let reject = |count: usize| {
        let lights: Vec<_> = (0..count).collect();
        let path = format!("{base}/views/left/reject/");
        let backend = &backend;
        async move { backend.post_json(&path, json!({ "lights": lights })).await }
    };
    ok("reject", reject(TREE_LIGHTS).await);
    assert_error(recalculate(&backend, &session).await, 422);
    assert_eq!(positions.read()["points"][0], original);

    let unfinished = backend.create("2d", 1).await;
    backend
        .act(&format!("/capture/sessions/{unfinished}/release/"))
        .await;
    let (status, body) = recalculate(&backend, &unfinished).await;
    assert_eq!((status, &body["code"]), (422, &json!("missing_views")));
}
