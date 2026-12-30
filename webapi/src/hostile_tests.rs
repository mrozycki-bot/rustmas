//! What the backend does with plugins which hang, crash or return nonsense, using the real limits.
//!
//! The plugin has to be built for WebAssembly first, so these tests are ignored by default:
//! `just test-plugins` builds it and runs them.

use std::time::Duration;

use animation_wrapper::wrap::wrap_plugin;
use serde_json::{Value, json};
use tokio::time::Instant;
use webapi_model::state::{Playing, StopReason};

use crate::{
    capture::tests::harness::{Backend, ORIGINAL_POINTS, TestDir, eventually, ok},
    resume,
};

const HOSTILE: &str = "io.rustmas.test.hostile";
const HEALTHY: &str = "io.rustmas.test.healthy";

/// The marker in the plugin which its behavior replaces.
const MARKER: &[u8] = b"RUSTMAS-HOSTILE-BEHAVIOR________________________________________";

/// For everything which has to go on working, on a busy computer without optimizations.
const PATIENCE: Duration = Duration::from_secs(10);

fn write_plugin(dir: &TestDir, id: &str, behavior: &str) {
    let path = std::env::var("RUSTMAS_HOSTILE_PLUGIN")
        .expect("RUSTMAS_HOSTILE_PLUGIN: run these tests with `just test-plugins`");
    let mut wasm = std::fs::read(path).unwrap();
    let at = wasm
        .windows(MARKER.len())
        .position(|part| part == MARKER)
        .expect("the marker in the plugin");
    let behavior = format!("{behavior:_<width$}", width = MARKER.len());
    wasm[at..at + MARKER.len()].copy_from_slice(behavior.as_bytes());
    write_bundle(dir, id, &wasm);
}

fn write_bundle(dir: &TestDir, id: &str, wasm: &[u8]) {
    let wasm_path = dir.0.join("plugin.wasm");
    let manifest = dir.0.join("manifest.json");
    std::fs::write(&wasm_path, wasm).unwrap();
    std::fs::write(
        &manifest,
        format!(
            r#"{{"id":"{id}","display_name":"Test","author":"test",
                "api_version":"0.9","version":"1.0","tags":[]}}"#
        ),
    )
    .unwrap();
    let bundle = dir.0.join("plugins").join(format!("{id}.crab"));
    wrap_plugin(&bundle, &wasm_path, &manifest, None).unwrap();
}

async fn start(dir: &TestDir) -> Backend {
    let backend = Backend::start(dir).await;
    backend.act("/animations/discover/").await;
    backend
}

fn playing(backend: &Backend) -> Playing {
    let state = backend.state.subscribe();
    let update = state.borrow().since(None);
    update.playing.unwrap()
}

fn stop_reason(backend: &Backend) -> Option<StopReason> {
    playing(backend).stopped.map(|stopped| {
        assert_eq!(stopped.animation_id, HOSTILE);
        stopped.reason
    })
}

async fn switch(backend: &Backend, id: &str) -> (u16, Value) {
    let body = json!({ "animation_id": id, "params": null });
    backend.post_json("/animations/switch/", body).await
}

/// Whether the lights show a frame of the plugin, one pixel for each point.
fn shows_animation(backend: &Backend) -> bool {
    let frame = backend.observer.last();
    frame.len() == ORIGINAL_POINTS.len() && frame.iter().all(|color| color.r == 9)
}

fn lights_off(backend: &Backend) -> bool {
    let frame = backend.observer.last();
    frame.len() == ORIGINAL_POINTS.len() && frame.iter().all(|color| color.r == 0)
}

/// The backend does everything it should, and soon.
async fn assert_usable(backend: &Backend) {
    let start = Instant::now();
    backend.read("/animations/list/").await;
    backend.read("/events/schema/").await;
    ok("switch to healthy", switch(backend, HEALTHY).await);
    eventually(|| async { shows_animation(backend) }).await;
    assert_eq!(stop_reason(backend), None);
    // Frames keep coming.
    let count = backend.observer.count();
    eventually(|| async { backend.observer.count() > count + 5 }).await;
    assert!(shows_animation(backend));

    let body = json!({ "values": { "level": 7.0 } });
    ok("set", backend.post_json("/params/", body).await);
    let values = backend.read("/params/").await["animation"]["values"].clone();
    assert_eq!(values, json!({ "level": 7.0 }));

    backend.act("/animations/turn_off/").await;
    eventually(|| async { lights_off(backend) }).await;
    assert!(start.elapsed() < PATIENCE, "{:?}", start.elapsed());
}

/// Uses the animation until it is stopped, but not for long.
async fn provoke(backend: &Backend) {
    let start = Instant::now();
    while stop_reason(backend).is_none() && start.elapsed() < Duration::from_secs(3) {
        let body = json!({ "values": { "level": 7.0 } });
        let (status, answer) = backend.post_json("/params/", body).await;
        assert!(matches!(status, 200 | 412), "{status}: {answer}");
        let event = json!({ "event": { "BeatEvent": { "bpm": 60.0 } } });
        ok("event", backend.post_json("/events/send/", event).await);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

enum Expected {
    /// It cannot be selected, so the animation before goes on.
    Refused,
    Stopped(StopReason),
    Plays,
}
use Expected::*;
use StopReason::*;

async fn check(behavior: &str, expected: Expected) {
    let dir = TestDir::new();
    write_plugin(&dir, HOSTILE, behavior);
    write_plugin(&dir, HEALTHY, "");
    let backend = start(&dir).await;
    ok("switch", switch(&backend, HEALTHY).await);

    let start = Instant::now();
    let (status, answer) = switch(&backend, HOSTILE).await;
    assert!(start.elapsed() < PATIENCE, "{:?}", start.elapsed());

    if let Refused = expected {
        assert_eq!(status, 406, "{answer}");
        assert_eq!(playing(&backend).animation.unwrap().id, HEALTHY);
        eventually(|| async { shows_animation(&backend) }).await;
    } else {
        assert_eq!(status, 200, "{answer}");
        provoke(&backend).await;
    }
    match expected {
        Refused => assert_eq!(stop_reason(&backend), None),
        Stopped(reason) => {
            assert_eq!(stop_reason(&backend), Some(reason));
            assert!(playing(&backend).animation.is_none());
            eventually(|| async { lights_off(&backend) }).await;
        }
        Plays => {
            assert_eq!(playing(&backend).animation.unwrap().id, HOSTILE);
            assert_eq!(stop_reason(&backend), None);
        }
    }

    assert_usable(&backend).await;
    backend.stop().await;
}

macro_rules! cases {
    ($($name:ident: $behavior:literal => $expected:expr,)*) => {$(
        #[actix_web::test]
        #[ignore = "needs the plugin built by `just test-plugins`"]
        async fn $name() {
            check($behavior, $expected).await;
        }
    )*};
}

cases! {
    healthy: "" => Plays,
    nothing_outside_is_reachable: "constructor:access:0" => Plays,
    wasi_works: "constructor:wasi:0" => Plays,
    printing: "update:print:2" => Plays,

    constructor_loops: "constructor:loop:0" => Refused,
    constructor_sleeps: "constructor:sleep:0" => Refused,
    constructor_panics: "constructor:panic:0" => Refused,
    constructor_exits: "constructor:exit:0" => Refused,
    constructor_fills_memory: "constructor:memory:0" => Refused,
    constructor_overflows_the_stack: "constructor:stack:0" => Refused,
    schema_loops: "get-schema:loop:0" => Refused,
    schema_is_huge: "get-schema:huge:0" => Refused,
    schema_is_invalid: "get-schema:invalid:0" => Refused,
    parameters_sleep: "get-parameters:sleep:0" => Refused,
    parameters_are_huge: "get-parameters:huge:0" => Refused,
    fps_loops: "get-fps:loop:0" => Refused,
    fps_is_nan: "get-fps:NaN:0" => Refused,
    fps_is_infinite: "get-fps:inf:0" => Refused,
    fps_is_negative: "get-fps:-1e-300:0" => Refused,

    schema_loops_later: "get-schema:loop:4" => Stopped(TimedOut),
    parameters_loop_later: "get-parameters:loop:5" => Stopped(TimedOut),
    parameters_get_huge: "get-parameters:huge:5" => Stopped(InvalidData),
    fps_gets_nan: "get-fps:NaN:2" => Stopped(InvalidData),

    setting_loops: "set-parameters:loop:0" => Stopped(TimedOut),
    setting_sleeps: "set-parameters:sleep:1" => Stopped(TimedOut),
    setting_panics: "set-parameters:panic:0" => Stopped(Crashed),
    event_loops: "on-event:loop:0" => Stopped(TimedOut),
    event_sleeps: "on-event:sleep:1" => Stopped(TimedOut),
    event_panics: "on-event:panic:0" => Stopped(Crashed),

    update_loops: "update:loop:0" => Stopped(TimedOut),
    update_loops_later: "update:loop:30" => Stopped(TimedOut),
    update_sleeps: "update:sleep:0" => Stopped(TimedOut),
    update_panics: "update:panic:10" => Stopped(Crashed),
    update_exits: "update:exit:0" => Stopped(Crashed),
    update_fills_memory: "update:memory:0" => Stopped(OutOfMemory),
    update_overflows_the_stack: "update:stack:0" => Stopped(Crashed),
    update_wants_random_bytes: "update:random:0" => Stopped(Crashed),
    update_leaks_timers: "update:timers:0" => Stopped(OutOfMemory),
    render_loops: "render:loop:0" => Stopped(TimedOut),
    render_sleeps: "render:sleep:0" => Stopped(TimedOut),
    render_panics: "render:panic:0" => Stopped(Crashed),

    // Annoying, but not broken.
    update_is_slow: "update:slow:0" => Plays,
    frames_are_huge: "render:huge:0" => Plays,
    frames_are_empty: "render:empty:0" => Plays,
    parameters_are_invalid: "get-parameters:invalid:0" => Plays,
    fps_is_tiny: "get-fps:1e-300:0" => Plays,
    fps_is_huge: "get-fps:1e300:0" => Plays,
}

/// Restarts the backend while an animation plays which cannot continue.
async fn check_restart(behavior: &str, reason: StopReason) {
    let dir = TestDir::new();
    write_plugin(&dir, HOSTILE, "");
    write_plugin(&dir, HEALTHY, "");
    let backend = start(&dir).await;
    ok("switch", switch(&backend, HOSTILE).await);
    backend.stop().await;
    write_plugin(&dir, HOSTILE, behavior);

    let start = Instant::now();
    let backend = Backend::start(&dir).await;
    assert!(start.elapsed() < PATIENCE, "{:?}", start.elapsed());

    eventually(|| async { stop_reason(&backend).is_some() }).await;
    assert_eq!(stop_reason(&backend), Some(reason));
    let storage = resume::Storage::new(backend.db.clone());
    eventually(|| async { storage.fetch_playing().await.unwrap().is_none() }).await;
    // It is still there to be selected.
    let list = backend.read("/animations/list/").await;
    assert_eq!(list["animations"].as_array().unwrap().len(), 2);
    assert_usable(&backend).await;
    backend.stop().await;

    let backend = Backend::start(&dir).await;
    assert_eq!(playing(&backend), Playing::default());
    backend.stop().await;
}

macro_rules! restarts {
    ($($name:ident: $behavior:literal => $reason:expr,)*) => {$(
        #[actix_web::test]
        #[ignore = "needs the plugin built by `just test-plugins`"]
        async fn $name() {
            check_restart($behavior, $reason).await;
        }
    )*};
}

restarts! {
    restart_constructor_loops: "constructor:loop:0" => TimedOut,
    restart_constructor_panics: "constructor:panic:0" => Crashed,
    restart_schema_loops: "get-schema:loop:0" => TimedOut,
    restart_parameters_sleep: "get-parameters:sleep:0" => TimedOut,
    restart_setting_loops: "set-parameters:loop:0" => TimedOut,
    restart_fps_is_nan: "get-fps:NaN:0" => InvalidData,
    restart_update_loops: "update:loop:0" => TimedOut,
    restart_render_fills_memory: "render:memory:3" => OutOfMemory,
}

#[actix_web::test]
#[ignore = "needs the plugin built by `just test-plugins`"]
async fn a_corrupt_plugin_is_refused() {
    let dir = TestDir::new();
    write_bundle(&dir, HOSTILE, b"\0asm\x0d\0\x01\0 and then something else");
    write_plugin(&dir, HEALTHY, "");
    let backend = start(&dir).await;

    let (status, answer) = switch(&backend, HOSTILE).await;

    assert_eq!(status, 406, "{answer}");
    assert_usable(&backend).await;
    backend.stop().await;
}

#[actix_web::test]
#[ignore = "needs the plugin built by `just test-plugins`"]
async fn other_requests_are_answered_while_a_plugin_hangs() {
    let dir = TestDir::new();
    write_plugin(&dir, HOSTILE, "update:loop:0");
    let backend = start(&dir).await;
    ok("switch", switch(&backend, HOSTILE).await);

    // The visualizer's points need no lock.
    let start = Instant::now();
    let mut answers = 0;
    while stop_reason(&backend).is_none() {
        backend.read("/visualizer/points/").await;
        answers += 1;
        assert!(start.elapsed() < PATIENCE);
    }

    assert!(answers > 5, "{answers}");
    backend.stop().await;
}
