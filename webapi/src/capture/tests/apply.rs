//! Replacing the points in use by applying a result.

use std::fs;

use animation_wrapper::wrap::wrap_plugin;
use rustmas_light_detection::{POSITIONS_VERSION, read_coordinates};
use serde_json::{Value, json};
use sqlx::Row;

use super::harness::*;

pub const PLUGIN_ID: &str = "io.rustmas.test.gray";

/// Installs the plugin of `plugin.wat`.
pub async fn install_plugin(dir: &TestDir, backend: &Backend) -> std::path::PathBuf {
    install_variant(dir, backend, PLUGIN_ID, "gray", |source| source).await
}

/// Installs a changed copy of `plugin.wat` as `<name>.crab`.
pub async fn install_variant(
    dir: &TestDir,
    backend: &Backend,
    id: &str,
    name: &str,
    change: impl FnOnce(String) -> String,
) -> std::path::PathBuf {
    let plugins = dir.0.join("plugins");
    let wasm = dir.0.join("plugin.wasm");
    let manifest = dir.0.join("manifest.json");
    fs::write(
        &wasm,
        wat::parse_str(change(include_str!("plugin.wat").into())).unwrap(),
    )
    .unwrap();
    fs::write(
        &manifest,
        format!(
            r#"{{"id":"{id}","display_name":"Gray","author":"test",
                "api_version":"0.9","version":"1.0","tags":[]}}"#
        ),
    )
    .unwrap();
    let path = plugins.join(format!("{name}.crab"));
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

/// Number of rows in the table of the points.
async fn stored(backend: &Backend) -> i64 {
    let query = sqlx::query("SELECT COUNT(*) FROM applied_points;");
    let row = query.fetch_one(&mut *backend.db.lock().await).await;
    row.unwrap().get(0)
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
    assert!(applied.get("backup").is_none());
    let points = read_coordinates(result.as_slice()).unwrap();
    assert_eq!(*backend.points.current(), points[..]);
    let source = backend.points.source().unwrap();
    assert_eq!(source.session, session);
    assert_eq!(source.inputs_revision, 4);
    assert_eq!(source.positions_version, Some(POSITIONS_VERSION));
    // After the original points, which are kept.
    assert_eq!(stored(&backend).await, 2);
    assert_eq!(visualizer_points(&backend).await, as_f32(&points));
    assert_eq!(backend.controller.lock().await.point_count(), TREE_LIGHTS);
    // The session has given up the lights, and the animation runs on the new points.
    assert!(!backend.lights_reserved().await);
    assert_eq!(backend.status(&session).await["active"], false);
    eventually(|| async { animated_lights(&backend) == TREE_LIGHTS }).await;
    assert_eq!(level(&backend).await, 7.0);

    // Again, without holding the lights: the same points.
    backend.act(&format!("{base}/apply/")).await;
    assert_eq!(*backend.points.current(), points[..]);

    // The points are the ones loaded after a restart, also without the captures.
    backend.stop().await;
    fs::rename(dir.captures(), dir.0.join("unplugged")).unwrap();
    let backend = Backend::start(&dir).await;
    assert_eq!(visualizer_points(&backend).await, as_f32(&points));
    assert_eq!(backend.points.source().unwrap(), source);
    switch_to_plugin(&backend).await;
    eventually(|| async { animated_lights(&backend) == TREE_LIGHTS }).await;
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
    assert_eq!(backend.points.current().len(), 7);
    assert_eq!(
        backend.read("/animations/list/").await["current_animation_id"],
        Value::Null
    );
    eventually(|| async { animated_lights(&backend) == 0 }).await;

    // Without an animation there is nothing to start again.
    let apply = format!("/capture/sessions/{session}/apply/");
    assert_eq!(
        backend.act(&apply).await["animation"],
        json!({ "state": "no_animation" })
    );

    // An animation whose file has disappeared.
    let other = backend.create("2d", 2).await;
    let lights = [Some((20, 20)), Some((60, 30))];
    backend.capture_view(&other, "front", &lights).await;
    let apply = format!("/capture/sessions/{other}/apply/");
    backend.act(&apply).await;
    switch_to_plugin(&backend).await;
    fs::remove_file(plugin).unwrap();
    assert_eq!(
        backend.act(&apply).await["animation"]["state"],
        "turned_off"
    );
}

#[actix_web::test]
async fn a_failed_apply_keeps_the_active_points() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    let query = sqlx::query("ALTER TABLE applied_points RENAME TO elsewhere;");
    query.execute(&mut *backend.db.lock().await).await.unwrap();

    let message = assert_error(backend.post(&format!("{base}/apply/")).await, 500);

    assert!(message.contains("cannot store the points"), "{message}");
    assert_eq!(*backend.points.current(), ORIGINAL_POINTS);
    assert_eq!(backend.controller.lock().await.point_count(), 3);

    let query = sqlx::query("ALTER TABLE elsewhere RENAME TO applied_points;");
    query.execute(&mut *backend.db.lock().await).await.unwrap();
    backend.act(&format!("{base}/apply/")).await;
    assert_eq!(backend.points.current().len(), TREE_LIGHTS);
}
