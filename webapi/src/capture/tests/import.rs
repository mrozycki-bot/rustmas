//! Importing the points file of earlier versions.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use rustmas_animator::ControllerConfig;
use serde_json::{Value, json};

use super::harness::*;
use crate::{
    capture::import_points,
    config::{CaptureConfig, RustmasConfig},
    db::SharedDbConnection,
    points::PointsStore,
};

const FILE: &str = "0.5,0.0,0.25\n-1.0,-1.0,-1.0\n0.1,0.30000000000000004,-0.5\n";
const POINTS: [(f64, f64, f64); 3] = [(0.5, 0.0, 0.25), (-1.0, -1.0, -1.0), (0.1, 0.1 + 0.2, -0.5)];

fn points_file(dir: &TestDir, content: &str) -> PathBuf {
    let path = dir.0.join("lights.csv");
    fs::write(&path, content).unwrap();
    path
}

async fn start(dir: &TestDir, points: InitialPoints) -> Backend {
    let options = Options {
        points,
        ..Options::default()
    };
    Backend::start_with(dir, options).await
}

async fn sessions(backend: &Backend) -> Vec<Value> {
    let list = backend.read("/capture/sessions/").await;
    list["sessions"].as_array().unwrap().clone()
}

/// The first step of a start with an empty database.
async fn import(dir: &TestDir, path: &Path) -> anyhow::Result<PointsStore> {
    let config = RustmasConfig {
        database_path: PathBuf::new(),
        controller: ControllerConfig {
            points_path: Some(path.to_owned()),
            lights: Vec::new(),
            plugin_path: PathBuf::new(),
        },
        capture: CaptureConfig {
            path: dir.captures(),
            ..CaptureConfig::default()
        },
        server: Default::default(),
        schedule: Default::default(),
    };
    let store = PointsStore::load(SharedDbConnection::in_memory().await).await?;
    import_points(&config, &store).await?;
    Ok(store)
}

#[actix_web::test]
async fn the_points_file_becomes_a_session_once() {
    let dir = TestDir::new();
    let path = points_file(&dir, FILE);
    let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let file = fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(modified).unwrap();
    let backend = start(&dir, InitialPoints::Import(path.clone())).await;

    assert_eq!(*backend.points.current(), POINTS);
    let listed = sessions(&backend).await;
    assert_eq!(listed.len(), 1);
    let session = listed[0]["id"].as_str().unwrap();
    assert_eq!(listed[0]["source"], "imported");
    assert_eq!(listed[0]["complete"], true);
    assert_eq!(listed[0]["kind"], "3d");
    assert_eq!(listed[0]["light_count"], 3);
    assert_eq!(listed[0]["created_at"], "2023-11-14T22:13:20Z");
    let up_to_date = json!({ "detections": false, "positions": false });
    assert_eq!(listed[0]["outdated"], up_to_date);
    let source = backend.points.source().unwrap();
    assert_eq!(source.session, session);
    assert_eq!(source.positions_version, None);
    backend.stop().await;

    // From now on the file doesn't matter.
    fs::write(&path, "nonsense").unwrap();
    let backend = start(&dir, InitialPoints::Import(path.clone())).await;
    assert_eq!(*backend.points.current(), POINTS);
    assert_eq!(sessions(&backend).await.len(), 1);
    assert_eq!(fs::read_to_string(&path).unwrap(), "nonsense");
}

#[actix_web::test]
async fn an_imported_session_can_be_applied_but_has_no_views() {
    let dir = TestDir::new();
    let path = points_file(&dir, FILE);
    let backend = start(&dir, InitialPoints::Import(path)).await;
    let imported = sessions(&backend).await[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let captured = backend.capture_tree().await;
    backend
        .act(&format!("/capture/sessions/{captured}/apply/"))
        .await;
    assert_eq!(backend.points.current().len(), TREE_LIGHTS);

    let base = format!("/capture/sessions/{imported}");
    let result = backend.read(&format!("{base}/result/")).await;
    assert_eq!(result["points"], json!(POINTS));
    assert_eq!(result["versions"]["positions"], Value::Null);
    let applied = backend.act(&format!("{base}/apply/")).await;
    assert_eq!(applied["point_count"], 3);
    assert_eq!(*backend.points.current(), POINTS);

    let status = backend.status(&imported).await;
    assert_eq!(status["source"], "imported");
    assert_error(backend.post(&format!("{base}/activate/")).await, 409);
    let from = json!({ "from": "detections" });
    assert_error(
        backend
            .post_json(&format!("{base}/recalculate/"), from)
            .await,
        409,
    );
    let view = format!("{base}/views/front");
    for action in ["aim", "start", "sync", "lights/0/skip", "lights/0/retake"] {
        assert_error(backend.post(&format!("{view}/{action}/")).await, 409);
    }
    for read in ["detections", "csv", "reference", "lights/0/on"] {
        assert_error(backend.get(&format!("{view}/{read}/")).await, 409);
    }
    let lights = json!({ "lights": [0] });
    assert_error(
        backend.post_json(&format!("{view}/reject/"), lights).await,
        409,
    );
    let trunk = json!({ "trunk": null });
    assert_error(
        backend.post_json(&format!("{view}/trunk/"), trunk).await,
        409,
    );
    assert_error(
        backend
            .upload(&format!("{view}/reference/"), png(None))
            .await,
        409,
    );

    // Its positions can't be computed again.
    fs::remove_file(dir.session(&imported).join("positions.json")).unwrap();
    assert_error(backend.get(&format!("{base}/result/")).await, 422);
    assert_eq!(*backend.points.current(), POINTS);
}

#[actix_web::test]
async fn an_interrupted_import_is_continued() {
    let dir = TestDir::new();
    let path = points_file(&dir, FILE);
    // Every start has an empty database, as if the ones before had not come to storing the points.
    let first = import(&dir, &path).await.unwrap().source().unwrap();
    let again = import(&dir, &path).await.unwrap().source().unwrap();
    assert_eq!(first, again);
    // Interrupted between the two files of the session.
    let positions = dir.session(&first.session).join("positions.json");
    let content = fs::read(&positions).unwrap();
    fs::remove_file(&positions).unwrap();
    let again = import(&dir, &path).await.unwrap().source().unwrap();
    assert_eq!(first, again);
    assert_eq!(fs::read(&positions).unwrap(), content);

    // Other points are another session.
    let other = points_file(&dir, "1,2,3\n4,5,3\n");
    let store = import(&dir, &other).await.unwrap();
    let other = store.source().unwrap().session;
    assert_ne!(other, first.session);
    let session = fs::read(dir.session(&other).join("session.json")).unwrap();
    let session: Value = serde_json::from_slice(&session).unwrap();
    assert_eq!(session["kind"], "2d");
}

#[actix_web::test]
async fn a_missing_points_file_is_looked_for_again_at_the_next_start() {
    let dir = TestDir::new();
    let path = dir.0.join("lights.csv");
    let backend = start(&dir, InitialPoints::Import(path.clone())).await;
    assert_eq!(backend.points.current().len(), 500);
    assert_eq!(backend.points.source(), None);
    assert!(sessions(&backend).await.is_empty());
    backend.stop().await;

    // What Docker leaves where a file to be mounted is missing.
    fs::create_dir(&path).unwrap();
    let backend = start(&dir, InitialPoints::Import(path.clone())).await;
    assert_eq!(backend.points.source(), None);
    backend.stop().await;

    fs::remove_dir(&path).unwrap();
    points_file(&dir, FILE);
    let backend = start(&dir, InitialPoints::Import(path)).await;
    assert_eq!(*backend.points.current(), POINTS);
    assert!(backend.points.source().is_some());
}

#[actix_web::test]
async fn a_damaged_points_file_is_an_error() {
    let dir = TestDir::new();
    for content in ["", "1,2\n", "1,2,x\n", "1,2,3\n1,2,NaN\n"] {
        let path = points_file(&dir, content);
        let error = import(&dir, &path).await.err().unwrap();
        assert!(error.to_string().contains("lights.csv"), "{error}");
    }
    assert!(!dir.captures().exists());
}

#[actix_web::test]
async fn the_points_are_used_even_if_no_session_can_be_created() {
    let dir = TestDir::new();
    let path = points_file(&dir, FILE);
    fs::write(dir.captures(), "in the way").unwrap();
    let store = import(&dir, &path).await.unwrap();
    assert_eq!(*store.current(), POINTS);
    assert_eq!(store.source(), None);
}

#[actix_web::test]
async fn a_fresh_start_uses_the_example_layout_until_a_capture_is_applied() {
    let dir = TestDir::new();
    let backend = start(&dir, InitialPoints::Example).await;
    assert_eq!(backend.points.current().len(), 500);
    assert_eq!(backend.controller.lock().await.point_count(), 500);
    assert!(sessions(&backend).await.is_empty());
    let session = backend.capture_tree().await;
    backend
        .act(&format!("/capture/sessions/{session}/apply/"))
        .await;
    backend.stop().await;

    let backend = start(&dir, InitialPoints::Example).await;
    assert_eq!(backend.points.current().len(), TREE_LIGHTS);
}
