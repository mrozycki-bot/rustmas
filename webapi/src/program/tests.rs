//! Playing playlists, with a clock which the tests move.

use std::{sync::Arc, time::Duration};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use webapi_model::state::{PlayingPlaylist, StateUpdate, StopReason};

use crate::{
    capture::tests::{
        apply::{PLUGIN_ID, install_plugin, install_variant},
        harness::{Backend, Options, TestDir, assert_error, eventually, ok},
    },
    clock::TestClock,
};

pub const OTHER: &str = "io.rustmas.test.other";
pub const CRASHING: &str = "io.rustmas.test.crashing";
const MISSING: &str = "io.rustmas.test.missing";

pub struct Test {
    pub dir: TestDir,
    pub backend: Backend,
    pub clock: Arc<TestClock>,
}

pub fn state(backend: &Backend) -> StateUpdate {
    backend.state.subscribe().borrow().since(None)
}

pub fn program(backend: &Backend) -> Option<PlayingPlaylist> {
    state(backend).program.unwrap().playlist
}

pub fn level(backend: &Backend) -> Option<f64> {
    let animation = state(backend).playing.unwrap().animation?;
    animation.values["level"].number()
}

/// An entry of a minute.
pub fn entry(animation: &str, level: f64) -> Value {
    json!({ "animation_id": animation, "values": { "level": level }, "duration_seconds": 60 })
}

pub fn entries(levels: &[f64]) -> Vec<Value> {
    levels.iter().map(|&l| entry(PLUGIN_ID, l)).collect()
}

/// The request which changes a playlist to have the entries given.
pub fn with_entries(playlist: &Value, entries: &[Value]) -> Value {
    json!({
        "revision": playlist["revision"], "name": playlist["name"],
        "shuffle": playlist["shuffle"], "entries": entries,
    })
}

impl Test {
    pub async fn new() -> Self {
        Self::at(DateTime::UNIX_EPOCH).await
    }

    pub async fn at(now: DateTime<Utc>) -> Self {
        let dir = TestDir::new();
        let clock = TestClock::at(now);
        let backend = Self::start(&dir, &clock).await;
        install_plugin(&dir, &backend).await;
        install_variant(&dir, &backend, OTHER, "other", |source| source).await;
        install_variant(&dir, &backend, CRASHING, "crashing", |source| {
            let render = r#"(func (export "render") (param i32) (result i32)"#;
            assert!(source.contains(render));
            source.replace(render, &format!("{render} unreachable"))
        })
        .await;
        Self {
            dir,
            backend,
            clock,
        }
    }

    async fn start(dir: &TestDir, clock: &Arc<TestClock>) -> Backend {
        let options = Options {
            clock: Some(clock.clone()),
            ..Options::default()
        };
        Backend::start_with(dir, options).await
    }

    /// Starts on the directory of a backend which was stopped.
    pub async fn start_again(dir: TestDir, clock: Arc<TestClock>) -> Self {
        let backend = Self::start(&dir, &clock).await;
        Self {
            dir,
            backend,
            clock,
        }
    }

    pub async fn restart(self) -> Self {
        self.backend.stop().await;
        let backend = Self::start(&self.dir, &self.clock).await;
        Self { backend, ..self }
    }

    pub async fn stop(self) {
        self.backend.stop().await;
    }

    pub async fn create(&self, entries: &[Value]) -> Value {
        let body = json!({ "name": "Evening", "entries": entries });
        ok("create", self.backend.post_json("/playlists/", body).await)
    }

    pub async fn replace(&self, playlist: &Value, body: Value) -> Value {
        let path = format!("/playlists/{}/", playlist["id"]);
        ok("replace", self.backend.put_json(&path, body).await)
    }

    pub async fn play(&self, playlist: &Value) {
        let body = json!({ "playlist_id": playlist["id"] });
        ok("play", self.backend.post_json("/program/play/", body).await);
    }

    /// Creates a playlist with the levels given and plays it.
    pub async fn playing(&self, levels: &[f64]) -> Value {
        let playlist = self.create(&entries(levels)).await;
        self.play(&playlist).await;
        playlist
    }

    /// Lets time pass, in which nothing has to happen at once.
    pub fn pass(&self, seconds: u64) {
        self.clock.advance(Duration::from_secs(seconds));
    }

    pub async fn expect_level(&self, expected: f64) {
        eventually(|| async { level(&self.backend) == Some(expected) }).await;
    }

    pub async fn expect_position(&self, expected: usize) {
        eventually(|| async {
            program(&self.backend).is_some_and(|program| program.position == expected)
        })
        .await;
    }

    /// Gives the backend the time to do something it shouldn't.
    pub async fn settle(&self) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    pub async fn switch(&self, animation: &str) {
        let body = json!({ "animation_id": animation, "params": null });
        let path = "/animations/switch/";
        ok("switch", self.backend.post_json(path, body).await);
    }
}

#[actix_web::test]
async fn entries_play_in_turn_and_loop() {
    let test = Test::new().await;
    let playlist = test.playing(&[1.0, 2.0, 3.0]).await;

    let first = program(&test.backend).unwrap();
    assert_eq!(playlist["id"], first.playlist_id);
    assert_eq!(playlist["entries"][0]["id"], first.entry_id);
    assert_eq!(first.name, "Evening");
    assert_eq!((first.position, first.entry_count), (1, 3));
    assert_eq!(
        (first.seconds_left, first.paused, first.waiting),
        (60, false, false)
    );
    assert_eq!(level(&test.backend), Some(1.0));
    assert!(!state(&test.backend).playing.unwrap().unsaved);

    test.pass(59);
    test.settle().await;
    assert_eq!(program(&test.backend).unwrap().seconds_left, 1);
    assert_eq!(level(&test.backend), Some(1.0));

    test.pass(1);
    for next in [2.0, 3.0, 1.0, 2.0] {
        test.expect_level(next).await;
        assert_eq!(program(&test.backend).unwrap().seconds_left, 60);
        test.pass(60);
    }
    test.stop().await;
}

#[actix_web::test]
async fn a_shuffled_playlist_plays_everything_once_per_round() {
    let test = Test::new().await;
    let body = json!({
        "name": "Party", "shuffle": true, "entries": entries(&[1.0, 2.0, 3.0, 4.0]),
    });
    let playlist = ok("create", test.backend.post_json("/playlists/", body).await);
    test.play(&playlist).await;

    let mut played = vec![level(&test.backend).unwrap()];
    for _ in 1..12 {
        let previous = program(&test.backend).unwrap().entry_id;
        test.pass(60);
        eventually(|| async { program(&test.backend).unwrap().entry_id != previous }).await;
        played.push(level(&test.backend).unwrap());
    }

    for round in played.chunks(4) {
        let mut round = round.to_vec();
        round.sort_by(f64::total_cmp);
        assert_eq!(round, [1.0, 2.0, 3.0, 4.0]);
    }
    test.stop().await;
}

#[actix_web::test]
async fn next_previous_and_pause() {
    let test = Test::new().await;
    for path in ["next", "previous", "pause", "continue"] {
        let path = format!("/program/{path}/");
        assert_error(test.backend.post(&path).await, 412);
    }
    test.playing(&[1.0, 2.0, 3.0]).await;

    test.backend.act("/program/next/").await;
    assert_eq!(level(&test.backend), Some(2.0));
    test.backend.act("/program/previous/").await;
    test.backend.act("/program/previous/").await;
    assert_eq!(level(&test.backend), Some(3.0));

    test.pass(20);
    test.backend.act("/program/pause/").await;
    test.pass(1000);
    test.settle().await;
    let paused = program(&test.backend).unwrap();
    assert_eq!((paused.paused, paused.seconds_left), (true, 40));
    assert_eq!(level(&test.backend), Some(3.0));

    test.backend.act("/program/continue/").await;
    assert!(!program(&test.backend).unwrap().paused);
    test.pass(39);
    test.settle().await;
    assert_eq!(level(&test.backend), Some(3.0));
    test.pass(1);
    test.expect_level(1.0).await;

    // Another entry isn't paused.
    test.backend.act("/program/pause/").await;
    test.backend.act("/program/next/").await;
    assert!(!program(&test.backend).unwrap().paused);
    test.stop().await;
}

#[actix_web::test]
async fn it_can_begin_with_any_entry() {
    let test = Test::new().await;
    let playlist = test.create(&entries(&[1.0, 2.0])).await;
    let play = |entry: Value| {
        let body = json!({ "playlist_id": playlist["id"], "entry_id": entry });
        test.backend.post_json("/program/play/", body)
    };

    ok("play", play(playlist["entries"][1]["id"].clone()).await);
    assert_eq!(level(&test.backend), Some(2.0));

    assert_error(play(json!(999)).await, 404);
    let missing = json!({ "playlist_id": 999 });
    assert_error(test.backend.post_json("/program/play/", missing).await, 404);
    assert_eq!(program(&test.backend).unwrap().position, 2);
    test.stop().await;
}

/// Entries whose animation is gone, crashes, or works.
async fn mixed_playlist(test: &Test, animations: &[&str]) -> Value {
    install_variant(&test.dir, &test.backend, MISSING, "missing", |source| {
        source
    })
    .await;
    let entries: Vec<_> = (1..)
        .zip(animations)
        .map(|(level, animation)| entry(animation, f64::from(level)))
        .collect();
    let playlist = test.create(&entries).await;
    let body = json!({ "animation_id": MISSING });
    let removed = test.backend.post_json("/animations/remove/", body).await;
    ok("remove", removed);
    playlist
}

#[actix_web::test]
async fn unavailable_and_crashing_entries_are_skipped() {
    let test = Test::new().await;
    let playlist = mixed_playlist(&test, &[MISSING, PLUGIN_ID, CRASHING, MISSING, OTHER]).await;

    test.play(&playlist).await;
    assert_eq!(program(&test.backend).unwrap().position, 2);

    // The one which crashes starts, and is replaced right away.
    test.pass(60);
    test.expect_position(5).await;
    assert_eq!(level(&test.backend), Some(5.0));
    test.pass(60);
    test.expect_position(2).await;
    test.backend.act("/program/previous/").await;
    test.expect_position(5).await;
    test.stop().await;
}

#[actix_web::test]
async fn clients_learn_which_entry_crashed() {
    let test = Test::new().await;
    let playlist = mixed_playlist(&test, &[CRASHING]).await;

    test.play(&playlist).await;

    // The only one there is, so the lights stay off.
    eventually(|| async { program(&test.backend).is_none() }).await;
    let playing = state(&test.backend).playing.unwrap();
    assert_eq!(playing.animation, None);
    let stopped = playing.stopped.unwrap();
    assert_eq!(
        (stopped.animation_id.as_str(), stopped.reason),
        (CRASHING, StopReason::Crashed)
    );
    test.pass(1000);
    test.settle().await;
    assert_eq!(state(&test.backend).playing.unwrap().animation, None);
    test.stop().await;
}

#[actix_web::test]
async fn a_playlist_with_nothing_to_play_changes_nothing() {
    let test = Test::new().await;
    test.switch(PLUGIN_ID).await;
    let broken = mixed_playlist(&test, &[MISSING, MISSING]).await;
    let empty = test.create(&[]).await;

    for playlist in [broken, empty] {
        let body = json!({ "playlist_id": playlist["id"] });
        assert_error(test.backend.post_json("/program/play/", body).await, 406);
        assert_eq!(program(&test.backend), None);
        assert_eq!(level(&test.backend), Some(50.0));
    }
    test.stop().await;
}

#[actix_web::test]
async fn the_lights_turn_off_when_everything_breaks() {
    let test = Test::new().await;
    test.playing(&[1.0, 2.0]).await;
    let body = json!({ "animation_id": PLUGIN_ID });
    ok(
        "remove",
        test.backend.post_json("/animations/remove/", body).await,
    );
    // What plays isn't affected.
    test.settle().await;
    assert_eq!(level(&test.backend), Some(1.0));

    test.pass(60);

    eventually(|| async { program(&test.backend).is_none() }).await;
    assert_eq!(state(&test.backend).playing.unwrap().animation, None);
    assert_error(test.backend.post("/program/next/").await, 412);
    test.stop().await;
}

#[actix_web::test]
async fn changes_of_the_playlist_playing_are_followed() {
    let test = Test::new().await;
    let playlist = test.playing(&[1.0, 2.0, 3.0]).await;
    let entry = |i: usize| playlist["entries"][i].clone();
    test.backend.act("/program/next/").await;
    test.pass(50);

    // Moved to the end, longer, with a new one after it.
    let mut longer = entry(1);
    longer["duration_seconds"] = 90.into();
    let new = self::entry(OTHER, 4.0);
    let body = with_entries(&playlist, &[entry(0), entry(2), longer, new]);
    let playlist = test.replace(&playlist, body).await;
    let playing = program(&test.backend).unwrap();
    assert_eq!((playing.position, playing.entry_count), (3, 4));
    assert_eq!(playing.seconds_left, 40);
    assert_eq!(level(&test.backend), Some(2.0));

    // Removed: the one after it takes its place.
    let entry = |i: usize| playlist["entries"][i].clone();
    let body = with_entries(&playlist, &[entry(0), entry(1), entry(3)]);
    let playlist = test.replace(&playlist, body).await;
    test.expect_level(4.0).await;
    assert_eq!(program(&test.backend).unwrap().position, 3);

    // Another playlist doesn't matter.
    let other = test.create(&entries(&[9.0])).await;
    let path = format!("/playlists/{}/", other["id"]);
    ok("delete", test.backend.delete(&path).await);
    test.settle().await;
    assert_eq!(level(&test.backend), Some(4.0));

    // Without this one, the lights turn off.
    let path = format!("/playlists/{}/", playlist["id"]);
    ok("delete", test.backend.delete(&path).await);
    eventually(|| async { program(&test.backend).is_none() }).await;
    assert_eq!(state(&test.backend).playing.unwrap().animation, None);
    test.stop().await;
}

#[actix_web::test]
async fn picking_an_animation_or_turning_off_ends_the_playlist() {
    let test = Test::new().await;
    let playlist = test.playing(&[1.0, 2.0]).await;
    let missing = json!({ "animation_id": MISSING, "params": null });
    let path = "/animations/switch/";
    assert_error(test.backend.post_json(path, missing).await, 404);
    assert!(program(&test.backend).is_some());

    test.switch(OTHER).await;
    assert_eq!(program(&test.backend), None);
    test.pass(1000);
    test.settle().await;
    assert_eq!(level(&test.backend), Some(50.0));

    test.play(&playlist).await;
    assert_eq!(level(&test.backend), Some(1.0));
    test.backend.act("/animations/turn_off/").await;
    assert_eq!(program(&test.backend), None);
    test.pass(1000);
    test.settle().await;
    assert_eq!(level(&test.backend), None);
    test.stop().await;
}

/// The path of the values of an entry.
fn values_path(playlist: &Value, index: usize) -> String {
    let entry = &playlist["entries"][index]["id"];
    format!("/playlists/{}/entries/{entry}/values/", playlist["id"])
}

#[actix_web::test]
async fn changed_values_last_until_the_entry_ends_or_are_kept_in_it() {
    let test = Test::new().await;
    let unsaved = || state(&test.backend).playing.unwrap().unsaved;
    let playlist = test.playing(&[1.0, 2.0]).await;
    let set = json!({ "values": { "level": 7.0 } });

    ok("set", test.backend.post_json("/params/", set.clone()).await);
    assert!(unsaved());
    assert_eq!(program(&test.backend).unwrap().position, 1);
    test.backend.act("/program/next/").await;
    assert!(!unsaved());
    test.backend.act("/program/next/").await;
    assert_eq!(level(&test.backend), Some(1.0));

    // Back to the values of the entry, not to those of the animation.
    ok("set", test.backend.post_json("/params/", set.clone()).await);
    test.backend.act("/params/reset/").await;
    assert_eq!((level(&test.backend), unsaved()), (Some(1.0), false));

    // Saving them for the animation doesn't change the entry.
    ok("set", test.backend.post_json("/params/", set.clone()).await);
    test.backend.act("/params/save/").await;
    assert!(unsaved());

    let path = values_path(&playlist, 0);
    ok("update", test.backend.put_json(&path, set).await);
    assert_eq!((level(&test.backend), unsaved()), (Some(7.0), false));
    test.backend.act("/animations/reload/").await;
    assert_eq!((level(&test.backend), unsaved()), (Some(7.0), false));
    assert_eq!(program(&test.backend).unwrap().position, 1);
    test.stop().await;
}

#[actix_web::test]
async fn a_late_change_does_not_reach_the_next_entry() {
    let test = Test::new().await;
    let playlist = test.playing(&[1.0, 2.0]).await;
    let set = |index: usize| {
        let entry = &playlist["entries"][index]["id"];
        json!({ "animation_id": PLUGIN_ID, "entry_id": entry, "values": { "level": 9.0 } })
    };
    ok("set", test.backend.post_json("/params/", set(0)).await);
    assert_eq!(level(&test.backend), Some(9.0));

    test.pass(60);
    test.expect_level(2.0).await;
    for path in ["/params/", "/params/reset/", "/params/save/"] {
        assert_error(test.backend.post_json(path, set(0)).await, 412);
    }
    assert_eq!(level(&test.backend), Some(2.0));

    // Nor an animation which isn't an entry anymore.
    test.switch(PLUGIN_ID).await;
    assert_error(test.backend.post_json("/params/", set(1)).await, 412);
    test.stop().await;
}

#[actix_web::test]
async fn a_capture_freezes_the_playlist() {
    let test = Test::new().await;
    let playlist = test.playing(&[1.0, 2.0]).await;
    test.pass(20);
    let session = test.backend.create("2d", 1).await;
    eventually(|| async { program(&test.backend).unwrap().waiting }).await;

    test.pass(1000);
    test.settle().await;
    let waiting = program(&test.backend).unwrap();
    assert_eq!((waiting.position, waiting.seconds_left), (1, 40));
    let body = json!({ "playlist_id": playlist["id"] });
    assert_error(test.backend.post_json("/program/play/", body).await, 409);
    for path in ["next", "previous"] {
        let path = format!("/program/{path}/");
        assert_error(test.backend.post(&path).await, 409);
    }

    let release = format!("/capture/sessions/{session}/release/");
    test.backend.act(&release).await;
    eventually(|| async { !program(&test.backend).unwrap().waiting }).await;
    assert_eq!(program(&test.backend).unwrap().seconds_left, 40);
    test.pass(40);
    test.expect_level(2.0).await;
    test.stop().await;
}

#[actix_web::test]
async fn the_playlist_goes_on_when_a_capture_times_out() {
    let dir = TestDir::new();
    let clock = TestClock::at(DateTime::UNIX_EPOCH);
    let options = Options {
        clock: Some(clock.clone()),
        idle_timeout: Some(Duration::from_millis(300)),
        ..Options::default()
    };
    let backend = Backend::start_with(&dir, options).await;
    install_plugin(&dir, &backend).await;
    let test = Test {
        dir,
        backend,
        clock,
    };
    test.playing(&[1.0, 2.0]).await;
    test.backend.create("2d", 1).await;
    eventually(|| async { program(&test.backend).unwrap().waiting }).await;

    eventually(|| async { !program(&test.backend).unwrap().waiting }).await;
    test.pass(60);
    test.expect_level(2.0).await;
    test.stop().await;
}

#[actix_web::test]
async fn applying_a_capture_keeps_the_entry_and_its_values() {
    let test = Test::new().await;
    test.playing(&[1.0, 2.0]).await;
    test.backend.act("/program/next/").await;
    test.pass(20);
    let set = json!({ "values": { "level": 9.0 } });
    ok("set", test.backend.post_json("/params/", set).await);
    let session = test.backend.capture_tree().await;

    let apply = format!("/capture/sessions/{session}/apply/");
    test.backend.act(&apply).await;

    eventually(|| async { !program(&test.backend).unwrap().waiting }).await;
    let playing = program(&test.backend).unwrap();
    assert_eq!((playing.position, playing.seconds_left), (2, 40));
    assert_eq!(level(&test.backend), Some(9.0));
    assert!(state(&test.backend).playing.unwrap().unsaved);
    test.backend.act("/params/reset/").await;
    assert_eq!(level(&test.backend), Some(2.0));
    test.pass(40);
    test.expect_level(1.0).await;
    test.stop().await;
}
