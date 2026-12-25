//! Lights which don't work, damaged data and files which can't be written.

use std::fs;

use serde_json::{Value, json};

use super::harness::*;

/// What the light controllers get for white and for the gray of all lights, after gamma
/// correction.
const WHITE_SENT: [u8; 3] = [255; 3];
const GRAY_SENT: [u8; 3] = [64; 3];
const OFF_SENT: [u8; 3] = [0; 3];

async fn backend_with(dir: &TestDir, lights: &[&MockLight]) -> Backend {
    Backend::start_with(
        dir,
        Options {
            lights: lights.iter().map(|light| light.config()).collect(),
            ..Options::default()
        },
    )
    .await
}

#[actix_web::test]
async fn lights_which_fail_are_reported() {
    let dir = TestDir::new();
    let (good, bad) = (MockLight::start().await, MockLight::start().await);
    let backend = backend_with(&dir, &[&good, &bad]).await;
    let session = backend.create("2d", 2).await;
    let base = format!("/capture/sessions/{session}/views/front");
    assert_eq!(backend.status(&session).await["physical_endpoints"], 2);

    // Starting and aiming need every light controller.
    bad.set(LightMode::Fail);
    let message = assert_error(backend.post(&format!("{base}/start/")).await, 503);
    assert!(message.contains("500"), "{message}");
    assert_error(backend.post(&format!("{base}/aim/")).await, 503);
    let status = backend.status(&session).await;
    assert_eq!(status["current_view"], Value::Null);
    assert_eq!(view_status(&status, "front")["latest"], Value::Null);
    assert_eq!(status["lights_ready"], false);
    assert_eq!(status["active"], true);
    assert!(status["light_error"].as_str().unwrap().contains("500"));
    assert!(!dir.session(&session).join("front").exists());

    bad.set(LightMode::Accept);
    backend.start_view(&session, "front").await;
    assert_eq!(good.last(), [OFF_SENT; 3], "padded to the active points");

    // An upload is accepted even if the lights can't be set for the next step.
    bad.set(LightMode::Fail);
    let off = ok(
        "off",
        backend
            .upload_light(&session, "front", 0, "off", png(None))
            .await,
    );
    assert_eq!(off["step"], light(0, "on"));
    assert_eq!(off["lights_ready"], false);
    assert!(
        off["light_error"].as_str().unwrap().contains("500"),
        "{off}"
    );
    assert_error(
        backend
            .upload_light(&session, "front", 0, "on", png(None))
            .await,
        409,
    );
    assert_error(backend.post(&format!("{base}/sync/")).await, 503);
    let status = backend.status(&session).await;
    assert_eq!(
        view_status(&status, "front")["latest"]["step"],
        light(0, "on")
    );
    assert_eq!(status["lights_ready"], false);

    bad.set(LightMode::Accept);
    let synced = backend.act(&format!("{base}/sync/")).await;
    assert_eq!(
        synced,
        json!({ "attempt": 1, "step": light(0, "on"), "lights_ready": true })
    );
    assert_eq!(bad.last(), [WHITE_SENT, OFF_SENT, OFF_SENT]);
    assert_eq!(good.last(), bad.last());

    // Skipping moves on even then.
    bad.set(LightMode::Fail);
    let skipped = backend.act(&format!("{base}/lights/0/skip/")).await;
    assert_eq!(skipped["step"], light(1, "off"));
    assert_eq!(skipped["lights_ready"], false);
    bad.set(LightMode::Accept);
    assert_eq!(backend.status(&session).await["lights_ready"], false);
    backend.act(&format!("{base}/sync/")).await;
    backend
        .capture_light(&session, "front", 1, Some((50, 50)))
        .await;
    assert_eq!(good.last(), [GRAY_SENT, GRAY_SENT, OFF_SENT]);

    backend
        .act(&format!("/capture/sessions/{session}/release/"))
        .await;
    eventually(|| async { good.last() == [OFF_SENT; 3] }).await;
    good.stop().await;
    bad.stop().await;
}

#[actix_web::test]
async fn a_lost_connection_to_the_only_light_controller() {
    let dir = TestDir::new();
    // Nothing listens there.
    let address = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap()
    };
    let lights = serde_json::from_value(json!({ "remote": format!("http://{address}/") })).unwrap();
    let backend = Backend::start_with(
        &dir,
        Options {
            lights: vec![lights],
            ..Options::default()
        },
    )
    .await;
    let session = backend.create("2d", 1).await;

    assert_error(
        backend
            .post(&format!("/capture/sessions/{session}/views/front/start/"))
            .await,
        503,
    );
}

#[actix_web::test]
async fn a_newer_request_overtakes_one_waiting_for_the_lights() {
    let dir = TestDir::new();
    let mock = MockLight::start().await;
    let backend = Backend::start_with(&dir, Options::held_light(&mock)).await;
    let session = backend.create("2d", 3).await;
    let base = format!("/capture/sessions/{session}");
    backend.start_view(&session, "front").await;

    // A sync while the lights of an accepted upload are pending.
    mock.set(LightMode::Hold);
    let sent = mock.count();
    let (upload, synced) = tokio::join!(
        backend.upload_light(&session, "front", 0, "off", png(None)),
        async {
            mock.wait_for_more_than(sent).await;
            // Not blocked by the pending upload.
            assert_eq!(backend.status(&session).await["lights_ready"], false);
            let path = format!("{base}/views/front/sync/");
            let (synced, ()) = tokio::join!(backend.post(&path), async {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                mock.set(LightMode::Accept);
            });
            synced
        }
    );
    let upload = ok("off", upload);
    assert_eq!(upload["step"], light(0, "on"));
    ok("sync", synced);
    assert_eq!(backend.status(&session).await["lights_ready"], true);

    // A skip while a start is pending: the start doesn't happen.
    mock.set(LightMode::Hold);
    let sent = mock.count();
    let start_path = format!("{base}/views/front/start/");
    let (started, skipped) = tokio::join!(backend.post(&start_path), async {
        mock.wait_for_more_than(sent).await;
        let path = format!("{base}/views/front/lights/0/skip/");
        let (skipped, ()) = tokio::join!(backend.post(&path), async {
            // Its frame is on the way once the step has moved on.
            eventually(|| async {
                let status = backend.status(&session).await;
                view_status(&status, "front")["latest"]["step"] == light(1, "off")
            })
            .await;
            mock.set(LightMode::Accept);
        });
        skipped
    });
    // Either the skip's frame replaced the start's before it was confirmed, or after.
    assert_error(started, 409);
    assert_eq!(ok("skip", skipped)["step"], light(1, "off"));
    let status = backend.status(&session).await;
    assert_eq!(view_status(&status, "front")["latest"]["attempt"], 1);
    assert_eq!(status["lights_ready"], true);

    // A release while the lights of an accepted upload are pending.
    mock.set(LightMode::Hold);
    let sent = mock.count();
    let (upload, ()) = tokio::join!(
        backend.upload_light(&session, "front", 1, "off", png(None)),
        async {
            mock.wait_for_more_than(sent).await;
            let path = format!("{base}/release/");
            let (released, ()) = tokio::join!(backend.act(&path), async {
                eventually(|| async { !backend.lights_reserved().await }).await;
                mock.set(LightMode::Accept);
            });
            assert_eq!(released, Value::Null);
        }
    );
    let upload = ok("off", upload);
    assert_eq!(upload["step"], light(1, "on"));
    assert_eq!(upload["lights_ready"], false);
    assert!(upload["light_error"].is_string(), "{upload}");
    assert!(!backend.lights_reserved().await);
    mock.stop().await;
}

#[actix_web::test]
async fn activating_while_the_lights_are_pending_needs_a_sync() {
    let dir = TestDir::new();
    let mock = MockLight::start().await;
    let backend = Backend::start_with(&dir, Options::held_light(&mock)).await;
    let session = backend.create("2d", 2).await;
    backend.start_view(&session, "front").await;
    mock.set(LightMode::Hold);
    let sent = mock.count();

    let (upload, ()) = tokio::join!(
        backend.upload_light(&session, "front", 0, "off", png(None)),
        async {
            mock.wait_for_more_than(sent).await;
            backend
                .act(&format!("/capture/sessions/{session}/activate/"))
                .await;
            // The older frame still gets through, which must not count.
            mock.set(LightMode::Accept);
        }
    );

    let upload = ok("off", upload);
    assert_eq!(upload["lights_ready"], false);
    assert!(upload["light_error"].is_string(), "{upload}");
    assert_eq!(backend.status(&session).await["lights_ready"], false);
    mock.stop().await;
}

#[actix_web::test]
async fn the_controller_stays_available_while_the_lights_are_pending() {
    let dir = TestDir::new();
    let mock = MockLight::start().await;
    let backend = Backend::start_with(&dir, Options::held_light(&mock)).await;
    let session = backend.create("2d", 2).await;
    mock.set(LightMode::Hold);
    let sent = mock.count();

    let path = format!("/capture/sessions/{session}/views/front/start/");
    let (started, ()) = tokio::join!(backend.post(&path), async {
        mock.wait_for_more_than(sent).await;
        // Needs the lock of the controller. The start is pending far longer than this.
        let list = backend.read("/animations/list/");
        tokio::time::timeout(std::time::Duration::from_secs(20), list)
            .await
            .expect("the controller is locked while the lights are pending");
        mock.set(LightMode::Accept);
    });

    ok("start", started);
    mock.stop().await;
}

#[actix_web::test]
async fn a_redo_leaves_unrecorded_attempts_alone() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("2d", 1).await;
    // As left behind by starts whose session file couldn't be saved.
    for number in [1, 2] {
        let attempt = dir
            .session(&session)
            .join(format!("front/attempt-{number}"));
        fs::create_dir_all(attempt.join("img/off")).unwrap();
        fs::write(attempt.join("img/off/000.png"), "kept").unwrap();
    }
    let before = files_under(&dir.session(&session).join("front"));

    backend
        .capture_view(&session, "front", &[Some((20, 20))])
        .await;

    let status = backend.status(&session).await;
    assert_eq!(view_status(&status, "front")["latest"]["attempt"], 3);
    for (path, content) in before {
        assert_eq!(fs::read(path).unwrap(), content);
    }
}

#[actix_web::test]
async fn empty_pictures_are_damaged() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("2d", 1).await;
    backend
        .capture_view(&session, "front", &[Some((20, 20))])
        .await;
    let attempt = dir.session(&session).join("front/attempt-1");

    for (file, path) in [
        ("img/off/000.png", "lights/0/off/"),
        ("img/on/000.png", "lights/0/on/"),
        ("img/on/000.png", "lights/0/marked/"),
        ("reference_raw.png", "reference/raw/"),
        ("reference_raw.png", "reference/"),
    ] {
        // As a power loss can leave a file.
        assert!(attempt.join(file).exists(), "{file}");
        fs::write(attempt.join(file), "").unwrap();

        let path = format!("/capture/sessions/{session}/views/front/{path}");
        let message = assert_error(backend.get(&path).await, 422);
        assert!(message.contains("empty"), "{message}");
    }
}

#[actix_web::test]
async fn a_session_which_cannot_be_accessed_keeps_the_lights() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("2d", 2).await;
    backend.start_view(&session, "front").await;
    let base = format!("/capture/sessions/{session}");
    let directory = dir.session(&session);
    let aside = dir.0.join("aside");
    // A link to itself can't be followed, whoever runs the tests.
    let break_access = || {
        fs::rename(&directory, &aside).unwrap();
        std::os::unix::fs::symlink(&session, &directory).unwrap();
    };

    break_access();
    assert_error(backend.get(&format!("{base}/")).await, 500);
    assert_error(backend.post(&format!("{base}/activate/")).await, 500);
    assert_error(
        backend
            .upload_light(&session, "front", 0, "off", png(None))
            .await,
        500,
    );
    assert_error(backend.post(&format!("{base}/delete/")).await, 500);
    let list = backend.read("/capture/sessions/").await;
    assert_eq!(list["sessions"][0]["state"], "damaged", "{list}");
    assert!(list["sessions"][0]["problem"].is_string(), "{list}");
    assert!(backend.lights_reserved().await);

    fs::remove_file(&directory).unwrap();
    fs::rename(&aside, &directory).unwrap();
    assert_eq!(backend.status(&session).await["lights_ready"], true);

    // Asking for the lights to be released works even then.
    break_access();
    assert_eq!(backend.act(&format!("{base}/release/")).await, Value::Null);
    assert!(!backend.lights_reserved().await);
    // Without them, the failure is reported.
    assert_error(backend.post(&format!("{base}/release/")).await, 500);
}

#[actix_web::test]
async fn damaged_sessions_do_not_affect_others() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let good = backend.create("2d", 3).await;
    let lights = [Some((20, 20)), Some((60, 30)), Some((100, 90))];
    backend.capture_view(&good, "front", &lights).await;
    backend
        .act(&format!("/capture/sessions/{good}/release/"))
        .await;
    let good_content = fs::read(dir.session(&good).join("session.json")).unwrap();
    let good_json: Value = serde_json::from_slice(&good_content).unwrap();

    let with = |change: fn(&mut Value)| {
        let mut json = good_json.clone();
        change(&mut json);
        serde_json::to_vec(&json).unwrap()
    };
    let damages: Vec<Option<Vec<u8>>> = vec![
        None,
        Some(Vec::new()),
        Some(vec![0; 4096]),
        Some(good_content[..good_content.len() / 2].to_vec()),
        Some(b"null".to_vec()),
        Some(with(|json| json["version"] = json!(2))),
        Some(with(|json| json["id"] = json!("20000101-000000-000"))),
        Some(with(|json| json["light_count"] = json!(0))),
        Some(with(|json| json["current_view"] = json!("left"))),
        Some(with(|json| {
            json["views"]["front"][0]["number"] = json!(4294967295u32)
        })),
        Some(with(|json| json["views"]["front"][0]["size"] = Value::Null)),
        Some(with(|json| {
            json["views"]["front"][0]["rejected"] = json!([3])
        })),
        Some(with(|json| {
            json["views"]["front"][0]["trunk"] = json!({ "x": 100_000, "y": 0 })
        })),
        Some(with(|json| {
            json["views"]["front"][0]["step"] =
                json!({ "type": "light", "index": 1, "picture": "on" })
        })),
        Some(with(|json| {
            json["views"]["front"][0]["step"] = json!({ "type": "reference" })
        })),
    ];
    // Each damaged session has the ID of the good one, as its directory says.
    let mut damaged = Vec::new();
    for (number, content) in damages.into_iter().enumerate() {
        let id = format!("20000101-000000-{number:03}");
        fs::create_dir_all(dir.session(&id).join("front")).unwrap();
        if let Some(content) = content {
            let content = match serde_json::from_slice::<Value>(&content) {
                Ok(mut json) if json["id"] == good.as_str() => {
                    json["id"] = json!(id);
                    serde_json::to_vec(&json).unwrap()
                }
                _ => content,
            };
            fs::write(dir.session(&id).join("session.json"), content).unwrap();
        }
        damaged.push(id);
    }
    // Things which aren't sessions.
    fs::write(
        dir.captures().join("sessions/20000101-000001-000"),
        "a file",
    )
    .unwrap();
    fs::create_dir_all(dir.captures().join("sessions/notes")).unwrap();
    backend.stop().await;

    let backend = Backend::start(&dir).await;
    let list = backend.read("/capture/sessions/").await;
    let sessions = list["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), damaged.len() + 1, "{list}");
    for (summary, id) in sessions.iter().zip(&damaged) {
        assert_eq!(summary["id"], id.as_str());
        assert_eq!(summary["state"], "damaged", "{summary}");
        assert!(summary["problem"].is_string(), "{summary}");
        assert_eq!(summary["kind"], Value::Null);
    }
    assert_eq!(sessions.last().unwrap()["state"], "inactive");
    assert_eq!(sessions.last().unwrap()["complete"], true);

    for id in &damaged {
        let base = format!("/capture/sessions/{id}");
        assert_error(backend.get(&format!("{base}/")).await, 422);
        assert_error(backend.post(&format!("{base}/activate/")).await, 422);
        assert_error(
            backend.post(&format!("{base}/views/front/start/")).await,
            422,
        );
        assert_error(backend.get(&format!("{base}/result/")).await, 422);
        assert_error(backend.post(&format!("{base}/apply/")).await, 422);
        backend.act(&format!("{base}/release/")).await;
    }
    assert!(!backend.lights_reserved().await);
    backend.result_csv(&good).await;
    for id in &damaged {
        backend
            .act(&format!("/capture/sessions/{id}/delete/"))
            .await;
    }
    let list = backend.read("/capture/sessions/").await;
    assert_eq!(list["sessions"].as_array().unwrap().len(), 1);
}

#[actix_web::test]
async fn a_session_damaged_while_active_can_be_released_and_deleted() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("2d", 2).await;
    let base = format!("/capture/sessions/{session}");
    backend.start_view(&session, "front").await;
    fs::write(dir.session(&session).join("session.json"), "{").unwrap();

    assert_error(
        backend
            .upload_light(&session, "front", 0, "off", png(None))
            .await,
        422,
    );
    assert_eq!(
        backend.read("/capture/sessions/").await["sessions"][0]["state"],
        "damaged"
    );
    backend.act(&format!("{base}/release/")).await;
    assert!(!backend.lights_reserved().await);
    backend.act(&format!("{base}/delete/")).await;
}

#[actix_web::test]
async fn an_active_session_removed_by_other_means_gives_up_the_lights() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("2d", 2).await;
    fs::remove_dir_all(dir.session(&session)).unwrap();

    assert_error(
        backend
            .post(&format!("/capture/sessions/{session}/release/"))
            .await,
        404,
    );

    assert!(!backend.lights_reserved().await);
    backend.create("2d", 2).await;
}

#[actix_web::test]
async fn damaged_view_files_are_noticed() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    let path = dir.session(&session).join("right/attempt-1/right.csv");
    let content = fs::read(&path).unwrap();
    let result = backend.result_csv(&session).await;
    let lines: Vec<&[u8]> = content.split_inclusive(|&b| b == b'\n').collect();
    // Otherwise the stored positions are the result, whatever happens to the measurements.
    fs::remove_file(dir.session(&session).join("positions.json")).unwrap();

    let damages: [Option<Vec<u8>>; 7] = [
        None,
        Some(Vec::new()),
        Some(vec![0; content.len()]),
        // Cut off inside a row, and between two rows.
        Some(content[..content.len() - 3].to_vec()),
        Some(lines[..TREE_LIGHTS - 1].concat()),
        Some([content.clone(), lines[0].to_vec()].concat()),
        Some([&b"\n"[..], &content].concat()),
    ];
    for damage in damages {
        match &damage {
            Some(damage) => fs::write(&path, damage).unwrap(),
            None => fs::remove_file(&path).unwrap(),
        }

        for read in [
            "result/",
            "result/csv/",
            "views/right/csv/",
            "views/right/detections/",
        ] {
            let message = assert_error(backend.get(&format!("{base}/{read}")).await, 422);
            assert!(message.contains("right"), "{message}");
        }
        assert_error(
            backend
                .post_json(
                    &format!("{base}/views/right/reject/"),
                    json!({ "lights": [0] }),
                )
                .await,
            422,
        );
        assert_error(backend.post(&format!("{base}/apply/")).await, 422);
        // A failed apply leaves the lights with the session.
        assert!(backend.lights_reserved().await);
        let status = backend.status(&session).await;
        let right = &view_status(&status, "right")["completed"];
        assert_eq!(right["detected"], Value::Null);
        assert!(right["problem"].is_string());
        assert_eq!(
            view_status(&status, "front")["completed"]["detected"],
            TREE_LIGHTS
        );
        backend
            .read(&format!("{base}/views/front/detections/"))
            .await;
    }
    assert_eq!(*backend.points.current(), ORIGINAL_POINTS);

    fs::write(&path, &content).unwrap();
    assert_eq!(backend.result_csv(&session).await, result);
}

#[actix_web::test]
async fn a_failed_write_leaves_the_step_to_be_done_again() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    // With debug images, which are written after the picture of a light.
    let request = json!({ "kind": "2d", "light_count": 2, "debug_images": true });
    let status = ok(
        "create",
        backend.post_json("/capture/sessions/", request).await,
    );
    let session = status["id"].as_str().unwrap().to_owned();
    backend.start_view(&session, "front").await;
    let attempt = dir.session(&session).join("front/attempt-1");
    // A file where a directory has to be makes writing fail, whoever runs the tests.
    let block = |name: &str| {
        let path = attempt.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "in the way").unwrap();
        path
    };
    let step = || async {
        let status = backend.status(&session).await;
        assert_eq!(status["lights_ready"], true);
        view_status(&status, "front")["latest"]["step"].clone()
    };

    let blocker = block("img/off");
    let message = assert_error(
        backend
            .upload_light(&session, "front", 0, "off", png(None))
            .await,
        500,
    );
    assert!(message.contains("cannot"), "{message}");
    assert_eq!(step().await, light(0, "off"));
    fs::remove_file(blocker).unwrap();
    ok(
        "off",
        backend
            .upload_light(&session, "front", 0, "off", png(None))
            .await,
    );

    // After the picture itself has been written.
    let blocker = block("debug");
    assert_error(
        backend
            .upload_light(&session, "front", 0, "on", png(None))
            .await,
        500,
    );
    assert_eq!(step().await, light(0, "on"));
    assert!(attempt.join("img/on/000.png").exists());
    fs::remove_file(blocker).unwrap();
    // The upload can be repeated in another format.
    ok(
        "on",
        backend
            .upload_light(&session, "front", 0, "on", jpeg(Some((30, 30))))
            .await,
    );
    assert!(!attempt.join("img/on/000.png").exists());
    assert!(attempt.join("img/on/000.jpg").exists());
    backend
        .capture_light(&session, "front", 1, Some((90, 80)))
        .await;

    // The view CSV.
    let blocker = attempt.join("front.csv");
    fs::create_dir_all(blocker.join("full")).unwrap();
    assert_error(
        backend.upload_reference(&session, "front", png(None)).await,
        500,
    );
    assert_eq!(step().await, reference_step());
    assert_error(
        backend
            .get(&format!("/capture/sessions/{session}/result/"))
            .await,
        422,
    );
    fs::remove_dir_all(blocker).unwrap();
    ok(
        "reference",
        backend.upload_reference(&session, "front", png(None)).await,
    );
    backend.result_csv(&session).await;

    // Nothing is left of the failed writes.
    let temporary: Vec<_> = files_under(&dir.session(&session))
        .into_iter()
        .filter(|(path, _)| path.to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(temporary.is_empty(), "{temporary:?}");
}

#[actix_web::test]
async fn a_damaged_off_picture_can_be_skipped() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.create("2d", 2).await;
    backend.start_view(&session, "front").await;
    ok(
        "off",
        backend
            .upload_light(&session, "front", 0, "off", png(None))
            .await,
    );
    let off = dir
        .session(&session)
        .join("front/attempt-1/img/off/000.png");

    for damage in [Some(Vec::new()), None] {
        match damage {
            Some(damage) => fs::write(&off, damage).unwrap(),
            None => fs::remove_file(&off).unwrap(),
        }
        let message = assert_error(
            backend
                .upload_light(&session, "front", 0, "on", png(None))
                .await,
            422,
        );
        assert!(message.contains("off picture"), "{message}");
    }
    let skipped = backend
        .act(&format!(
            "/capture/sessions/{session}/views/front/lights/0/skip/"
        ))
        .await;
    assert_eq!(skipped["step"], light(1, "off"));
}

#[actix_web::test]
async fn an_unusable_capture_directory_is_reported() {
    let dir = TestDir::new();
    fs::write(dir.captures(), "in the way").unwrap();
    let backend = Backend::start(&dir).await;

    assert_error(
        backend
            .post_json(
                "/capture/sessions/",
                json!({ "kind": "2d", "light_count": 1 }),
            )
            .await,
        500,
    );
    // The lights stay with the animation.
    assert!(!backend.lights_reserved().await);
    assert_error(backend.get("/capture/sessions/").await, 500);
    assert_eq!(*backend.points.current(), ORIGINAL_POINTS);
}
