//! Marking the trunk, which puts it in the middle of the result.

use std::fs;

use serde_json::{Value, json};

use super::harness::*;

async fn points(backend: &Backend, session: &str) -> (Vec<[f64; 3]>, Value) {
    let result = backend
        .read(&format!("/capture/sessions/{session}/result/"))
        .await;
    let points = serde_json::from_value(result["points"].clone()).unwrap();
    (points, result["trunk"].clone())
}

/// By how much the points have moved, which must be the same for all of them.
fn moved(before: &[[f64; 3]], after: &[[f64; 3]]) -> [f64; 3] {
    let difference = |i: usize| [0, 1, 2].map(|axis| after[i][axis] - before[i][axis]);
    for i in 0..before.len() {
        for axis in 0..3 {
            // The active points are 32-bit numbers.
            assert!((difference(i)[axis] - difference(0)[axis]).abs() < 1e-6);
        }
    }
    difference(0)
}

#[actix_web::test]
async fn the_marked_trunk_is_in_the_middle_of_a_finished_capture() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    backend.act(&format!("{base}/release/")).await;
    let original_csv = backend.result_csv(&session).await;
    let (original, axes) = points(&backend, &session).await;
    assert_eq!(axes, json!({ "x": false, "z": false }));
    let mark = |view: &'static str, trunk: Value| {
        let path = format!("{base}/views/{view}/trunk/");
        let backend = &backend;
        async move {
            let body = json!({ "trunk": trunk, "attempt": 1 });
            ok("trunk", backend.post_json(&path, body).await)
        }
    };

    // The tree of the harness is around pixel 80. Its trunk is 10 pixels to the right of that from
    // the front, and 5 to the left from the right. 50 pixels are 1.
    let answer = mark("front", json!({ "x": 90, "y": 100 })).await;
    assert_eq!(answer["trunk"], json!({ "x": 90, "y": 100 }));
    let (front_only, axes) = points(&backend, &session).await;
    assert_eq!(axes, json!({ "x": true, "z": false }));
    let offset = moved(&original, &front_only);
    assert!(offset[0].abs() > 0.05, "{offset:?}");
    assert!(offset[1].abs() < 1e-9 && offset[2].abs() < 1e-9);

    mark("right", json!({ "x": 75, "y": 20 })).await;
    let (both, axes) = points(&backend, &session).await;
    assert_eq!(axes, json!({ "x": true, "z": true }));
    let offset = moved(&front_only, &both);
    assert!(
        offset[0].abs() < 1e-9 && offset[2].abs() > 0.05,
        "{offset:?}"
    );
    // Moving the mark to the right moves the lights to the left.
    mark("front", json!({ "x": 95, "y": 100 })).await;
    let (further, _) = points(&backend, &session).await;
    assert!(moved(&both, &further)[0] < -0.05);

    // Applying uses the marks, and doing it twice changes nothing.
    for _ in 0..2 {
        ok("apply", backend.post(&format!("{base}/apply/")).await);
        let active = backend.read("/visualizer/points/").await;
        let active: Vec<[f64; 3]> = serde_json::from_value(active["points"].clone()).unwrap();
        let offset = moved(&further, &active);
        assert!(offset.iter().all(|o| o.abs() < 1e-6), "{offset:?}");
    }

    // The marks survive a restart, and removing them gives the original result.
    backend.stop().await;
    let backend = Backend::start(&dir).await;
    assert_eq!(points(&backend, &session).await.0, further);
    for view in ["front", "right", "right"] {
        let path = format!("{base}/views/{view}/trunk/");
        let answer = ok(
            "trunk",
            backend.post_json(&path, json!({ "trunk": null })).await,
        );
        assert!(answer.get("trunk").is_none());
    }
    assert_eq!(backend.result_csv(&session).await, original_csv);
}

#[actix_web::test]
async fn wrong_trunk_marks_change_nothing_and_a_redo_starts_without_one() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}/views/front");
    let path = format!("{base}/trunk/");
    let detections = backend.read(&format!("{base}/detections/")).await;
    let (width, height) = (&detections["width"], &detections["height"]);
    ok(
        "trunk",
        backend
            .post_json(&path, json!({ "trunk": { "x": 80, "y": 60 } }))
            .await,
    );
    let session_file = dir.session(&session).join("session.json");
    let saved = fs::read(&session_file).unwrap();

    for (body, status) in [
        (json!({ "trunk": { "x": width, "y": 0 } }), 400),
        (json!({ "trunk": { "x": 0, "y": height } }), 400),
        (json!({ "trunk": { "x": -1, "y": 0 } }), 400),
        (json!({ "trunk": { "x": 1 } }), 400),
        // An empty request must not remove the mark.
        (json!({}), 400),
        (json!({ "trunk": null, "attempt": 2 }), 409),
    ] {
        assert_error(backend.post_json(&path, body).await, status);
    }
    assert_eq!(fs::read(&session_file).unwrap(), saved);

    backend
        .capture_view(&session, "front", &tree_view("front"))
        .await;
    let detections = backend.read(&format!("{base}/detections/")).await;
    assert_eq!(detections["attempt"], 2);
    assert!(detections.get("trunk").is_none());

    // A flat layout has no trunk.
    backend
        .act(&format!("/capture/sessions/{session}/release/"))
        .await;
    let flat = backend.create("2d", 2).await;
    let path = format!("/capture/sessions/{flat}/views/front/trunk/");
    let body = json!({ "trunk": { "x": 1, "y": 1 } });
    assert_error(backend.post_json(&path, body).await, 422);
}
