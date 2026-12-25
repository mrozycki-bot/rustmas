//! Rejecting and restoring detections.

use std::fs;

use rustmas_light_detection::{compute_3d, read_view, write_positions};
use serde_json::json;

use super::harness::*;

/// What the computation gives for the view CSV files of a session, with the confidence of some
/// detections, given as view and light, set to 0.
async fn computed_with_zeroed(
    backend: &Backend,
    session: &str,
    zeroed: &[(&str, usize)],
) -> Vec<u8> {
    let mut views = Vec::new();
    for view in VIEWS {
        let csv = backend.view_csv(session, view).await;
        let mut rows = read_view(csv.as_slice()).unwrap();
        for &(_, light) in zeroed.iter().filter(|(v, _)| *v == view) {
            rows[light].confidence = 0.0;
        }
        views.push(rows);
    }
    let positions = compute_3d(&views[0], &views[1], &views[2], &views[3]).unwrap();
    let mut csv = Vec::new();
    write_positions(&mut csv, &positions).unwrap();
    csv
}

#[actix_web::test]
async fn rejecting_is_the_same_as_setting_the_confidence_to_zero() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    backend.act(&format!("{base}/release/")).await;
    let original = backend.result_csv(&session).await;
    let measured = backend.view_csv(&session, "back").await;
    let pictures = files_under(&dir.session(&session).join("back"));
    let reject = |view: &'static str, lights: &'static [usize]| {
        let path = format!("{base}/views/{view}/reject/");
        let backend = &backend;
        async move {
            ok(
                "reject",
                backend.post_json(&path, json!({ "lights": lights })).await,
            )
        }
    };

    let detections = reject("back", &[4]).await;
    assert_eq!(detections["detections"][4]["rejected"], true);
    // The measurement is kept.
    assert_eq!(detections["detections"][4]["detected"], true);
    assert_eq!(backend.view_csv(&session, "back").await, measured);
    assert_eq!(files_under(&dir.session(&session).join("back")), pictures);
    let rejected = backend.result_csv(&session).await;
    assert_ne!(rejected, original);
    assert_eq!(
        rejected,
        computed_with_zeroed(&backend, &session, &[("back", 4)]).await
    );

    // Idempotent, also with a light given twice.
    assert_eq!(reject("back", &[4, 4]).await, detections);
    assert_eq!(backend.result_csv(&session).await, rejected);
    assert_eq!(reject("back", &[]).await, detections);

    reject("front", &[7, 8]).await;
    assert_eq!(
        backend.result_csv(&session).await,
        computed_with_zeroed(
            &backend,
            &session,
            &[("back", 4), ("front", 7), ("front", 8)]
        )
        .await
    );
    let status = backend.status(&session).await;
    assert_eq!(view_status(&status, "front")["completed"]["rejected"], 2);
    assert_eq!(
        view_status(&status, "front")["completed"]["detected"],
        TREE_LIGHTS
    );

    // One bad index changes nothing.
    let saved = fs::read(dir.session(&session).join("session.json")).unwrap();
    for (action, lights) in [
        ("reject", json!([1, TREE_LIGHTS])),
        ("restore", json!([4, 1000])),
        ("reject", json!([1, -1])),
        ("reject", json!("all")),
    ] {
        let path = format!("{base}/views/back/{action}/");
        assert_error(
            backend.post_json(&path, json!({ "lights": lights })).await,
            400,
        );
    }
    assert_error(
        backend.post(&format!("{base}/views/back/reject/")).await,
        400,
    );
    assert_eq!(
        fs::read(dir.session(&session).join("session.json")).unwrap(),
        saved
    );

    // Restoring gives the original result back, byte for byte. Restoring twice is fine.
    for (view, lights) in [("back", [4, 5]), ("front", [7, 8]), ("front", [7, 8])] {
        let path = format!("{base}/views/{view}/restore/");
        let answer = ok(
            "restore",
            backend.post_json(&path, json!({ "lights": lights })).await,
        );
        assert_eq!(answer["detections"][lights[0]]["rejected"], false);
    }
    assert_eq!(backend.result_csv(&session).await, original);
    assert!(!backend.lights_reserved().await);
}

#[actix_web::test]
async fn rejections_survive_a_restart_and_a_redo_starts_clean() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    let original = backend.result_csv(&session).await;
    ok(
        "reject",
        backend
            .post_json(
                &format!("{base}/views/back/reject/"),
                json!({ "lights": [4] }),
            )
            .await,
    );
    let rejected = backend.result_csv(&session).await;
    backend.stop().await;

    let backend = Backend::start(&dir).await;
    assert_eq!(backend.result_csv(&session).await, rejected);

    backend.act(&format!("{base}/activate/")).await;
    backend
        .capture_view(&session, "back", &tree_view("back"))
        .await;

    let detections = backend
        .read(&format!("{base}/views/back/detections/"))
        .await;
    assert_eq!(detections["attempt"], 2);
    assert_eq!(detections["detections"][4]["rejected"], false);
    assert_eq!(backend.result_csv(&session).await, original);
}

#[actix_web::test]
async fn a_request_about_an_older_attempt_changes_nothing() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let lights = [Some((20, 20)), Some((60, 30)), Some((100, 90))];
    let session = backend.create("2d", lights.len()).await;
    let base = format!("/capture/sessions/{session}/views/front");
    let send = |action: &str, body: serde_json::Value| {
        let path = format!("{base}/{action}/");
        let backend = &backend;
        async move { backend.post_json(&path, body).await }
    };
    // Nothing has been completed.
    backend.start_view(&session, "front").await;
    assert_error(
        send("reject", json!({ "lights": [1], "attempt": 1 })).await,
        422,
    );
    backend.capture_view(&session, "front", &lights).await;
    let attempt = ok(
        "detections",
        backend.get(&format!("{base}/detections/")).await,
    )["attempt"]
        .as_u64()
        .unwrap();
    ok(
        "reject",
        send("reject", json!({ "lights": [0], "attempt": attempt })).await,
    );
    // The view is redone while someone is still looking at the earlier attempt.
    backend.capture_view(&session, "front", &lights).await;
    ok("reject", send("reject", json!({ "lights": [2] })).await);
    let session_file = dir.session(&session).join("session.json");
    let saved = fs::read(&session_file).unwrap();

    for (action, lights) in [("reject", [1]), ("restore", [2])] {
        for stale in [attempt, attempt + 2] {
            let body = json!({ "lights": lights, "attempt": stale });
            let message = assert_error(send(action, body).await, 409);
            assert!(message.contains("attempt"), "{message}");
        }
        let body = json!({ "lights": lights, "attempt": "2" });
        assert_error(send(action, body).await, 400);
    }
    assert_eq!(fs::read(&session_file).unwrap(), saved);

    // An unfinished redo doesn't count: the latest completed attempt does.
    backend.start_view(&session, "front").await;
    let current = attempt + 1;
    let answer = ok(
        "reject",
        send("reject", json!({ "lights": [1], "attempt": current })).await,
    );
    assert_eq!(answer["attempt"], current);
    assert_eq!(answer["detections"][1]["rejected"], true);
    let answer = ok(
        "restore",
        send("restore", json!({ "lights": [1, 2], "attempt": current })).await,
    );
    assert_eq!(answer["detections"][1]["rejected"], false);
    assert_eq!(answer["detections"][2]["rejected"], false);
    // Without an attempt, the latest completed one is changed.
    let answer = ok("reject", send("reject", json!({ "lights": [1] })).await);
    assert_eq!(answer["attempt"], current);
    assert_eq!(answer["detections"][1]["rejected"], true);
}

#[actix_web::test]
async fn rejecting_too_many_lights_fails_the_result_only() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    let original = backend.result_csv(&session).await;
    let all: Vec<usize> = (0..TREE_LIGHTS).collect();
    for lights in [&all[1..], &all[..]] {
        for action in ["reject", "restore"] {
            let path = format!("{base}/views/left/{action}/");
            ok(
                action,
                backend.post_json(&path, json!({ "lights": lights })).await,
            );
            if action == "reject" {
                let message = assert_error(backend.get(&format!("{base}/result/")).await, 422);
                assert!(message.contains("left"), "{message}");
                assert_error(backend.post(&format!("{base}/apply/")).await, 422);
                // The view itself can still be reviewed.
                backend
                    .read(&format!("{base}/views/left/detections/"))
                    .await;
            }
        }
        assert_eq!(backend.result_csv(&session).await, original);
    }

    // Without any light seen both from the front or back and from a side, there are no positions
    // at all.
    for view in VIEWS {
        let sideways = view == "right" || view == "left";
        let lights: Vec<usize> = (0..TREE_LIGHTS)
            .filter(|&i| (i < TREE_LIGHTS / 2) == sideways)
            .collect();
        let path = format!("{base}/views/{view}/reject/");
        ok(
            "reject",
            backend.post_json(&path, json!({ "lights": lights })).await,
        );
    }
    let message = assert_error(backend.get(&format!("{base}/result/")).await, 422);
    assert!(message.contains("3D position"), "{message}");
    assert_eq!(*backend.points.current(), ORIGINAL_POINTS);
}

#[actix_web::test]
async fn the_pictures_of_the_reviewed_attempt_can_be_read_during_a_redo() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let first = [Some((20, 20)), Some((60, 30))];
    let session = backend.create("2d", first.len()).await;
    let base = format!("/capture/sessions/{session}/views/front");
    backend.capture_view(&session, "front", &first).await;
    let reviewed = ok(
        "detections",
        backend.get(&format!("{base}/detections/")).await,
    )["attempt"]
        .as_u64()
        .unwrap();

    // A redo has taken the on picture of light 0 again, elsewhere.
    backend.start_view(&session, "front").await;
    backend
        .capture_light(&session, "front", 0, Some((100, 90)))
        .await;
    let on = |query: String| {
        let backend = &backend;
        let path = format!("{base}/lights/0/on/{query}");
        async move { backend.bytes(&path).await }
    };
    let (status, _, latest) = on(String::new()).await;
    assert_eq!(status, 200);
    assert_eq!(latest, png(Some((100, 90))));
    let (status, _, same) = on(format!("?attempt={}", reviewed + 1)).await;
    assert_eq!(status, 200);
    assert_eq!(same, latest);
    let (status, content_type, old) = on(format!("?attempt={reviewed}")).await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&old));
    assert_eq!(content_type, "image/png");
    assert_eq!(old, png(first[0]));

    for (query, expected) in [
        (format!("?attempt={}", reviewed + 2), 409),
        ("?attempt=x".to_owned(), 400),
    ] {
        let (status, _, body) = on(query).await;
        assert_eq!(status, expected, "{}", String::from_utf8_lossy(&body));
    }
}
