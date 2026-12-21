//! Replacing the active points: applying a result and centering.

use std::{fs, path::Path};

use animation_wrapper::wrap::wrap_plugin;
use rustmas_light_detection::read_coordinates;
use serde_json::{Value, json};

use super::harness::*;

pub const PLUGIN_ID: &str = "io.rustmas.test.gray";

/// Installs the plugin of `plugin.wat`.
pub async fn install_plugin(dir: &TestDir, backend: &Backend) -> std::path::PathBuf {
    let plugins = dir.0.join("plugins");
    let wasm = dir.0.join("plugin.wasm");
    let manifest = dir.0.join("manifest.json");
    fs::write(&wasm, wat::parse_str(include_str!("plugin.wat")).unwrap()).unwrap();
    fs::write(
        &manifest,
        format!(
            r#"{{"id":"{PLUGIN_ID}","display_name":"Gray","author":"test",
                "api_version":"0.9","version":"1.0","tags":[]}}"#
        ),
    )
    .unwrap();
    let path = plugins.join("gray.crab");
    wrap_plugin(&path, &wasm, &manifest, None).unwrap();
    backend.act("/animations/discover/").await;
    path
}

pub async fn switch_to_plugin(backend: &Backend) {
    ok(
        "switch",
        backend
            .post_json(
                "/animations/switch/",
                json!({ "animation_id": PLUGIN_ID, "params": null }),
            )
            .await,
    );
}

async fn level(backend: &Backend) -> Value {
    backend.read("/params/").await["animation"]["values"]["level"].clone()
}

/// Number of lights which the plugin renders, one per point.
fn animated_lights(backend: &Backend) -> usize {
    backend
        .observer
        .last()
        .iter()
        .filter(|color| color.r == 9)
        .count()
}

fn points_in(path: &Path) -> Vec<(f64, f64, f64)> {
    read_coordinates(fs::read(path).unwrap().as_slice()).unwrap()
}

async fn visualizer_points(backend: &Backend) -> Vec<(f32, f32, f32)> {
    serde_json::from_value(backend.read("/visualizer/points/").await["points"].clone()).unwrap()
}

fn as_f32(points: &[(f64, f64, f64)]) -> Vec<(f32, f32, f32)> {
    points
        .iter()
        .map(|&(x, y, z)| (x as f32, y as f32, z as f32))
        .collect()
}

#[actix_web::test]
async fn applying_replaces_the_points_and_reloads_the_animation() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    install_plugin(&dir, &backend).await;
    switch_to_plugin(&backend).await;
    eventually(|| async { animated_lights(&backend) == 3 }).await;
    // The saved value differs from the current one.
    backend.act("/params/save/").await;
    ok(
        "set",
        backend
            .post_json("/params/", json!({ "values": { "level": 7.0 } }))
            .await,
    );
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    let result = backend.result_csv(&session).await;
    assert_eq!(visualizer_points(&backend).await.len(), 3);

    let applied = backend.act(&format!("{base}/apply/")).await;

    assert_eq!(applied["point_count"], TREE_LIGHTS);
    assert_eq!(
        applied["animation"],
        json!({ "state": "reloaded", "animation_id": PLUGIN_ID })
    );
    let backups = dir.backups();
    assert_eq!(backups.len(), 1);
    assert_eq!(applied["backup"], backups[0].to_str().unwrap());
    assert_eq!(fs::read_to_string(&backups[0]).unwrap(), ORIGINAL_POINTS);
    assert_eq!(fs::read(dir.points_file()).unwrap(), result);
    let points = points_in(&dir.points_file());
    assert_eq!(visualizer_points(&backend).await, as_f32(&points));
    assert_eq!(backend.controller.lock().await.point_count(), TREE_LIGHTS);
    // The session has given up the lights, and the animation runs on the new points.
    assert!(!backend.lights_reserved().await);
    assert_eq!(backend.status(&session).await["active"], false);
    eventually(|| async { animated_lights(&backend) == TREE_LIGHTS }).await;
    assert_eq!(level(&backend).await, 7.0);

    // Again, without holding the lights: another backup, and the same points.
    backend.act(&format!("{base}/apply/")).await;
    assert_eq!(dir.backups().len(), 2);
    assert_eq!(fs::read(dir.points_file()).unwrap(), result);

    // The points are the ones loaded after a restart.
    backend.stop().await;
    let backend = Backend::start(&dir).await;
    assert_eq!(visualizer_points(&backend).await, as_f32(&points));
}

#[actix_web::test]
async fn an_animation_which_cannot_be_reloaded_is_turned_off() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let plugin = install_plugin(&dir, &backend).await;
    switch_to_plugin(&backend).await;
    // The plugin refuses to start with 7 points.
    let session = backend.create("2d", 7).await;
    let lights: Vec<_> = (0..7).map(|i| Some((10 + 20 * i, 10 + 13 * i))).collect();
    backend.capture_view(&session, "front", &lights).await;

    let applied = backend
        .act(&format!("/capture/sessions/{session}/apply/"))
        .await;

    assert_eq!(applied["point_count"], 7);
    assert_eq!(applied["animation"]["state"], "turned_off");
    assert_eq!(applied["animation"]["animation_id"], PLUGIN_ID);
    assert!(applied["animation"]["reason"].is_string(), "{applied}");
    assert_eq!(points_in(&dir.points_file()).len(), 7);
    assert_eq!(
        backend.read("/animations/list/").await["current_animation_id"],
        Value::Null
    );
    eventually(|| async { animated_lights(&backend) == 0 }).await;

    // An animation whose file has disappeared.
    let centered = backend
        .post_json("/points/center/", json!({ "x": 0, "y": 0, "z": 0 }))
        .await;
    assert_eq!(
        ok("center", centered)["animation"],
        json!({ "state": "no_animation" })
    );
    fs::write(dir.points_file(), ORIGINAL_POINTS).unwrap();
    backend.stop().await;
    let backend = Backend::start(&dir).await;
    switch_to_plugin(&backend).await;
    fs::remove_file(plugin).unwrap();
    let centered = ok(
        "center",
        backend
            .post_json("/points/center/", json!({ "x": 1, "y": 0, "z": 0 }))
            .await,
    );
    assert_eq!(centered["animation"]["state"], "turned_off");
}

#[actix_web::test]
async fn centering_the_active_points() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let original = points_in(&dir.points_file());

    for body in [
        json!({}),
        json!({ "x": 1, "y": 1 }),
        json!({ "x": "1", "y": 1, "z": 1 }),
        json!({ "x": null, "y": 1, "z": 1 }),
    ] {
        assert_error(backend.post_json("/points/center/", body).await, 400);
    }
    assert_error(
        backend
            .upload("/points/center/", b"{\"x\":1e999,\"y\":0,\"z\":0}".to_vec())
            .await,
        400,
    );
    assert_eq!(
        fs::read_to_string(dir.points_file()).unwrap(),
        ORIGINAL_POINTS
    );
    assert!(dir.backups().is_empty());

    let offset = json!({ "x": 0.25, "y": -1.0, "z": 0.5 });
    let centered = ok(
        "center",
        backend.post_json("/points/center/", offset.clone()).await,
    );
    assert_eq!(centered["point_count"], 3);
    assert_eq!(centered["animation"], json!({ "state": "no_animation" }));
    let expected: Vec<_> = original
        .iter()
        .map(|p| (p.0 - 0.25, p.1 + 1.0, p.2 - 0.5))
        .collect();
    assert_eq!(points_in(&dir.points_file()), expected);
    assert_eq!(visualizer_points(&backend).await, as_f32(&expected));
    assert_eq!(
        fs::read_to_string(&dir.backups()[0]).unwrap(),
        ORIGINAL_POINTS
    );

    // Centering works on the active points, so twice moves twice.
    ok("center", backend.post_json("/points/center/", offset).await);
    assert_eq!(points_in(&dir.points_file())[0], (0.0, 2.0, -1.0));
    assert_eq!(dir.backups().len(), 2);
    assert_eq!(points_in(&dir.backups()[1]), expected);
}

#[actix_web::test]
async fn a_points_file_which_cannot_be_renamed_over_is_overwritten() {
    use std::os::unix::fs::MetadataExt;

    let dir = TestDir::new();
    let backend = Backend::start_with(
        &dir,
        Options {
            failing_rename: true,
            ..Options::default()
        },
    )
    .await;
    let inode = fs::metadata(dir.points_file()).unwrap().ino();
    let session = backend.capture_tree().await;
    let result = backend.result_csv(&session).await;

    // Longer, then shorter than before.
    backend
        .act(&format!("/capture/sessions/{session}/apply/"))
        .await;
    assert_eq!(fs::read(dir.points_file()).unwrap(), result);
    let short = backend.create("2d", 2).await;
    backend
        .capture_view(&short, "front", &[Some((20, 20)), Some((90, 70))])
        .await;
    backend
        .act(&format!("/capture/sessions/{short}/apply/"))
        .await;

    assert_eq!(
        fs::read(dir.points_file()).unwrap(),
        backend.result_csv(&short).await
    );
    assert_eq!(fs::metadata(dir.points_file()).unwrap().ino(), inode);
    assert_eq!(fs::read(&dir.backups()[1]).unwrap(), result);
    let leftovers: Vec<_> = fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .filter(|name| name.to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[actix_web::test]
async fn a_linked_points_file_stays_a_link() {
    let dir = TestDir::new();
    let target = dir.0.join("elsewhere.csv");
    fs::rename(dir.points_file(), &target).unwrap();
    std::os::unix::fs::symlink(&target, dir.points_file()).unwrap();
    let backend = Backend::start(&dir).await;

    ok(
        "center",
        backend
            .post_json("/points/center/", json!({ "x": 1, "y": 0, "z": 0 }))
            .await,
    );

    assert!(
        fs::symlink_metadata(dir.points_file())
            .unwrap()
            .is_symlink()
    );
    assert_eq!(points_in(&target)[0], (-0.5, 0.0, 0.0));
}

#[actix_web::test]
async fn a_failed_apply_keeps_the_active_points() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    // No backup can be made.
    fs::write(dir.captures().join("backups"), "in the way").unwrap();

    let message = assert_error(backend.post(&format!("{base}/apply/")).await, 500);

    assert!(message.contains("back up"), "{message}");
    assert_eq!(
        fs::read_to_string(dir.points_file()).unwrap(),
        ORIGINAL_POINTS
    );
    assert_eq!(backend.points.current().len(), 3);
    assert_eq!(backend.controller.lock().await.point_count(), 3);

    fs::remove_file(dir.captures().join("backups")).unwrap();
    backend.act(&format!("{base}/apply/")).await;
    assert_eq!(backend.points.current().len(), TREE_LIGHTS);
}
