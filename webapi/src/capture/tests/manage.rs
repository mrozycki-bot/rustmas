//! Naming, archiving and moving captures, and which one is in use.

use serde_json::{Value, json};

use super::harness::*;

async fn details(backend: &Backend, session: &str, change: Value) -> (u16, Value) {
    let path = format!("/capture/sessions/{session}/details/");
    backend.post_json(&path, change).await
}

async fn offset(backend: &Backend, session: &str, x: f64, y: f64, z: f64) -> (u16, Value) {
    let path = format!("/capture/sessions/{session}/offset/");
    backend
        .post_json(&path, json!({ "x": x, "y": y, "z": z }))
        .await
}

/// The entry of the list, whose fields have to be those of the status.
async fn summary(backend: &Backend, session: &str) -> Value {
    let list = backend.read("/capture/sessions/").await;
    let summary = list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|summary| summary["id"] == session)
        .unwrap()
        .clone();
    let status = backend.status(session).await;
    for field in ["name", "description", "source", "archived", "usage"] {
        assert_eq!(summary[field], status[field], "{field}");
    }
    summary
}

async fn points(backend: &Backend, session: &str) -> Vec<[f64; 3]> {
    let path = format!("/capture/sessions/{session}/result/");
    serde_json::from_value(backend.read(&path).await["points"].clone()).unwrap()
}

#[actix_web::test]
async fn captures_can_be_named_and_described() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("2d", 1).await;
    let before = summary(&backend, &session).await;
    assert_eq!(
        (&before["name"], &before["description"]),
        (&json!(null), &json!(null))
    );

    let status = ok(
        "name",
        details(&backend, &session, json!({ "name": "  Salon \u{1f384} " })).await,
    );
    assert_eq!(status["name"], "Salon \u{1f384}");
    // What isn't given stays.
    let text = "First line\nand another";
    ok(
        "describe",
        details(&backend, &session, json!({ "description": text })).await,
    );
    let after = summary(&backend, &session).await;
    assert_eq!(after["name"], "Salon \u{1f384}");
    assert_eq!(after["description"], text);

    ok(
        "remove",
        details(&backend, &session, json!({ "name": null })).await,
    );
    let after = summary(&backend, &session).await;
    assert_eq!(
        (&after["name"], &after["description"]),
        (&json!(null), &json!(text))
    );
    ok(
        "empty",
        details(&backend, &session, json!({ "description": " \n" })).await,
    );
    assert_eq!(
        summary(&backend, &session).await["description"],
        json!(null)
    );

    // The limits count characters, not bytes.
    let longest = json!({ "name": "\u{17c}".repeat(100), "description": "\u{17c}".repeat(2000) });
    ok("longest", details(&backend, &session, longest).await);
    for wrong in [
        json!({ "name": "" }),
        json!({ "name": "  " }),
        json!({ "name": "a\nb" }),
        json!({ "name": "a".repeat(101) }),
        json!({ "description": "a".repeat(2001) }),
        json!({ "name": "fine", "description": "a".repeat(2001) }),
        json!({ "name": 1 }),
    ] {
        assert_error(details(&backend, &session, wrong).await, 400);
    }
    assert_eq!(
        summary(&backend, &session).await["name"],
        "\u{17c}".repeat(100)
    );
    assert_error(details(&backend, "1", json!({ "name": "a" })).await, 404);
    backend.stop().await;
}

#[actix_web::test]
async fn a_capture_can_be_named_when_created() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let create = async |name: Value| {
        let request = json!({ "kind": "2d", "light_count": 1, "name": name });
        backend.post_json("/capture/sessions/", request).await
    };
    // Refused before it takes the lights.
    assert_error(create(json!("a\nb")).await, 400);
    assert!(!backend.lights_reserved().await);

    let status = ok("create", create(json!(" Balcony ")).await);
    assert_eq!(status["name"], "Balcony");
    // Without the harness: another session can have the same name.
    let first = status["id"].as_str().unwrap().to_owned();
    backend
        .act(&format!("/capture/sessions/{first}/release/"))
        .await;
    let status = ok("create", create(json!("Balcony")).await);
    assert_eq!(status["name"], "Balcony");
    backend.stop().await;
}

#[actix_web::test]
async fn an_archived_capture_can_only_be_read_unarchived_and_deleted() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    // It holds the lights.
    assert_error(backend.post(&format!("{base}/archive/")).await, 409);
    backend.act(&format!("{base}/release/")).await;
    let before = points(&backend, &session).await;

    assert_eq!(
        backend.act(&format!("{base}/archive/")).await["archived"],
        true
    );
    // An answer may have been lost.
    backend.act(&format!("{base}/archive/")).await;
    assert_eq!(summary(&backend, &session).await["archived"], true);

    assert_error(
        details(&backend, &session, json!({ "name": "a" })).await,
        409,
    );
    assert_error(offset(&backend, &session, 1.0, 0.0, 0.0).await, 409);
    for action in ["activate", "apply", "views/front/aim", "views/front/start"] {
        assert_error(backend.post(&format!("{base}/{action}/")).await, 409);
    }
    for (action, body) in [
        ("recalculate", json!({ "from": "detections" })),
        ("views/front/reject", json!({ "lights": [0] })),
        ("views/front/restore", json!({ "lights": [0] })),
        ("views/front/trunk", json!({ "trunk": { "x": 1, "y": 1 } })),
    ] {
        assert_error(
            backend.post_json(&format!("{base}/{action}/"), body).await,
            409,
        );
    }
    assert_eq!(points(&backend, &session).await, before);
    backend
        .read(&format!("{base}/views/front/detections/"))
        .await;
    backend.act(&format!("{base}/release/")).await;

    backend.act(&format!("{base}/unarchive/")).await;
    backend.act(&format!("{base}/unarchive/")).await;
    ok(
        "name",
        details(&backend, &session, json!({ "name": "a" })).await,
    );
    backend.act(&format!("{base}/archive/")).await;
    backend.act(&format!("{base}/delete/")).await;
    assert!(!dir.session(&session).exists());
    backend.stop().await;
}

#[actix_web::test]
async fn the_capture_in_use_can_be_neither_archived_nor_deleted() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let first = backend.capture_tree().await;
    let first_base = format!("/capture/sessions/{first}");
    backend.act(&format!("{first_base}/apply/")).await;
    let second = backend.capture_tree().await;
    let second_base = format!("/capture/sessions/{second}");
    assert_eq!(summary(&backend, &first).await["usage"], "in_use");
    assert_eq!(summary(&backend, &second).await["usage"], "unused");

    // As a client sends it which knows nothing about captures in use.
    let message = assert_error(backend.post(&format!("{first_base}/delete/")).await, 409);
    assert!(message.contains("in use"), "{message}");
    assert_error(backend.post(&format!("{first_base}/archive/")).await, 409);
    assert_eq!(summary(&backend, &first).await["archived"], false);
    // Also when it holds the lights, which it keeps, or has changed.
    backend.act(&format!("{second_base}/release/")).await;
    backend.act(&format!("{first_base}/activate/")).await;
    ok("offset", offset(&backend, &first, 0.5, 0.0, 0.0).await);
    assert_error(backend.post(&format!("{first_base}/delete/")).await, 409);
    assert!(backend.lights_reserved().await);
    backend.act(&format!("{first_base}/release/")).await;
    // And when it is damaged.
    let file = dir.session(&first).join("session.json");
    let content = std::fs::read(&file).unwrap();
    std::fs::write(&file, "{").unwrap();
    let list = backend.read("/capture/sessions/").await;
    assert_eq!(list["sessions"][0]["state"], "damaged");
    assert_eq!(list["sessions"][0]["usage"], "in_use");
    assert_error(backend.post(&format!("{first_base}/delete/")).await, 409);
    std::fs::write(&file, content).unwrap();

    backend.act(&format!("{second_base}/apply/")).await;
    assert_eq!(summary(&backend, &first).await["usage"], "unused");
    assert_eq!(summary(&backend, &second).await["usage"], "in_use");
    backend.act(&format!("{first_base}/archive/")).await;
    backend.act(&format!("{first_base}/delete/")).await;
    backend.stop().await;
}

#[actix_web::test]
async fn a_capture_tells_that_it_has_changed_since_it_was_applied() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    let usage = async || summary(&backend, &session).await["usage"].clone();
    backend.act(&format!("{base}/apply/")).await;
    assert_eq!(usage().await, "in_use");
    let applied = backend.points.current();

    ok(
        "name",
        details(&backend, &session, json!({ "name": "a" })).await,
    );
    assert_eq!(usage().await, "in_use");

    // And back.
    ok("offset", offset(&backend, &session, 0.5, 0.0, 0.0).await);
    assert_eq!(usage().await, "in_use_changed");
    ok("offset", offset(&backend, &session, 0.0, 0.0, 0.0).await);
    assert_eq!(usage().await, "in_use");

    let reject = json!({ "lights": [3] });
    ok(
        "reject",
        backend
            .post_json(&format!("{base}/views/front/reject/"), reject)
            .await,
    );
    assert_eq!(usage().await, "in_use_changed");
    assert_eq!(backend.points.current(), applied);
    backend.act(&format!("{base}/apply/")).await;
    assert_eq!(usage().await, "in_use");

    // As if an older algorithm had computed them, and the positions applied were from that.
    let file = dir.session(&session).join("positions.json");
    let mut positions: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    positions["positions_version"] = json!(null);
    std::fs::write(&file, positions.to_string()).unwrap();
    backend.act(&format!("{base}/apply/")).await;
    assert_eq!(usage().await, "in_use");
    let recalculate = json!({ "from": "detections" });
    ok(
        "recalculate",
        backend
            .post_json(&format!("{base}/recalculate/"), recalculate)
            .await,
    );
    assert_eq!(usage().await, "in_use_changed");

    // Without the stored positions, the same ones will be computed.
    backend.act(&format!("{base}/apply/")).await;
    std::fs::remove_file(&file).unwrap();
    assert_eq!(usage().await, "in_use");
    backend.stop().await;
}

#[actix_web::test]
async fn an_offset_moves_the_positions_but_computes_nothing() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    points(&backend, &session).await;
    let file = dir.session(&session).join("positions.json");
    let mut positions: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    positions["points"][3] = json!(null);
    std::fs::write(&file, positions.to_string()).unwrap();
    let before = points(&backend, &session).await;
    assert_eq!(before[3], [-1.0; 3]);
    let stored = std::fs::read(&file).unwrap();

    // Repeating it changes nothing.
    for _ in 0..2 {
        let status = ok("offset", offset(&backend, &session, 0.25, 0.0, -0.5).await);
        assert_eq!(status["offset"], json!({ "x": 0.25, "y": 0.0, "z": -0.5 }));
    }
    let expected: Vec<_> = before
        .iter()
        .enumerate()
        .map(|(light, &[x, y, z])| match light {
            3 => [-1.0; 3],
            _ => [x - 0.25, y, z + 0.5],
        })
        .collect();
    assert_eq!(points(&backend, &session).await, expected);
    assert_eq!(std::fs::read(&file).unwrap(), stored);

    // The tree follows when it is applied, also after a restart.
    assert_ne!(backend.points.current().len(), expected.len());
    backend.act(&format!("{base}/apply/")).await;
    let expected: Vec<_> = expected.iter().map(|&[x, y, z]| (x, y, z)).collect();
    assert_eq!(*backend.points.current(), expected[..]);
    assert_eq!(backend.points.source().unwrap().offset, [0.25, 0.0, -0.5]);
    backend.stop().await;
    let backend = Backend::start(&dir).await;
    assert_eq!(*backend.points.current(), expected[..]);
    assert_eq!(summary(&backend, &session).await["usage"], "in_use");

    for wrong in [
        json!({ "x": 1.0, "y": 1.0 }),
        json!({ "x": 1.0, "y": 1.0, "z": null }),
        json!({ "x": 1.0, "y": 1.0, "z": 1001.0 }),
        json!({ "x": 1.0, "y": -1e300, "z": 1.0 }),
    ] {
        assert_error(
            backend.post_json(&format!("{base}/offset/"), wrong).await,
            400,
        );
    }
    backend.stop().await;
}
