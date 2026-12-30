//! The websocket at `/state/`: what clients get to know about changes made by others.

use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{Duration, timeout},
};
use webapi_model::state::{PlayingValues, PointsInUse, Program, StateUpdate};

use crate::{
    capture::tests::{
        apply::{PLUGIN_ID, install_plugin, switch_to_plugin},
        harness::{Backend, TestDir, ok},
    },
    program::tests::{Test, entries, with_entries},
};

/// Reads the messages of the websocket.
struct Watcher(TcpStream);

impl Watcher {
    async fn connect(backend: &Backend) -> Self {
        let mut socket = TcpStream::connect(backend.address).await.unwrap();
        let request = format!(
            "GET /state/ HTTP/1.1\r\nHost: {}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
             Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
            backend.address
        );
        socket.write_all(request.as_bytes()).await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(socket.read_u8().await.unwrap());
        }
        assert!(head.starts_with(b"HTTP/1.1 101"));
        Self(socket)
    }

    async fn read(&mut self) -> StateUpdate {
        // An unfragmented text frame, which servers don't mask.
        assert_eq!(self.0.read_u8().await.unwrap(), 0x81);
        let length = match self.0.read_u8().await.unwrap() {
            126 => self.0.read_u16().await.unwrap() as usize,
            127 => self.0.read_u64().await.unwrap() as usize,
            length => length as usize,
        };
        let mut data = vec![0; length];
        self.0.read_exact(&mut data).await.unwrap();
        serde_json::from_slice(&data).unwrap()
    }

    async fn next(&mut self) -> StateUpdate {
        timeout(Duration::from_secs(10), self.read()).await.unwrap()
    }

    /// The next message, which has to be about nothing but the values.
    async fn next_values(&mut self) -> PlayingValues {
        let update = self.next().await;
        assert_eq!(
            (update.playing, update.animations, update.event_generators),
            (None, None, None)
        );
        assert_eq!((update.points, update.captures), (None, None));
        update.values.unwrap()
    }

    async fn assert_silent(&mut self) {
        assert!(
            timeout(Duration::from_millis(200), self.read())
                .await
                .is_err()
        );
    }
}

async fn set(backend: &Backend, values: Value) -> (u16, Value) {
    backend
        .post_json(
            "/params/",
            json!({ "animation_id": PLUGIN_ID, "values": values }),
        )
        .await
}

#[actix_web::test]
async fn a_new_client_gets_the_whole_state() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;

    let update = Watcher::connect(&backend).await.next().await;
    assert_eq!(update.playing.unwrap().animation, None);
    assert_eq!(update.values, None);
    assert_eq!(update.animations, Some(vec![]));
    assert_eq!(update.event_generators, Some(vec![]));
    let points = update.points.unwrap();
    assert_eq!((points.revision, points.session.as_deref()), (1, Some("0")));
    assert!(update.captures.is_some());

    install_plugin(&dir, &backend).await;
    switch_to_plugin(&backend).await;
    ok("set", set(&backend, json!({ "level": 7.0 })).await);

    let update = Watcher::connect(&backend).await.next().await;
    let playing = update.playing.unwrap();
    assert!(playing.unsaved);
    let animation = playing.animation.unwrap();
    assert_eq!(animation.id, PLUGIN_ID);
    assert_eq!(animation.values["level"].number(), Some(7.0));
    assert_eq!(animation.schema.parameters.len(), 1);
    assert_eq!(update.animations.unwrap().len(), 1);
    backend.stop().await;
}

#[actix_web::test]
async fn changes_reach_every_client() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let mut watchers = [
        Watcher::connect(&backend).await,
        Watcher::connect(&backend).await,
    ];
    for watcher in &mut watchers {
        watcher.next().await;
    }

    install_plugin(&dir, &backend).await;
    for watcher in &mut watchers {
        let update = watcher.next().await;
        assert_eq!(update.animations.unwrap()[0].id, PLUGIN_ID);
        assert_eq!(update.playing, None);
    }

    switch_to_plugin(&backend).await;
    for watcher in &mut watchers {
        let playing = watcher.next().await.playing.unwrap();
        assert_eq!(playing.animation.unwrap().id, PLUGIN_ID);
        assert!(!playing.unsaved);
    }

    // Unsaved, saved, unsaved again, and back to the saved value by hand.
    let level = |values: &PlayingValues| values.values["level"].number().unwrap();
    let answer = ok("set", set(&backend, json!({ "level": 7.0 })).await);
    for watcher in &mut watchers {
        let update = watcher.next().await;
        assert_eq!(answer["revision"], update.revision);
        let values = update.values.unwrap();
        assert_eq!((level(&values), values.unsaved), (7.0, true));
    }
    backend.act("/params/save/").await;
    for watcher in &mut watchers {
        assert!(!watcher.next_values().await.unsaved);
    }
    ok("set", set(&backend, json!({ "level": 8.0 })).await);
    ok("set", set(&backend, json!({ "level": 7.0 })).await);
    for watcher in &mut watchers {
        let mut values = watcher.next_values().await;
        // The first change may be skipped.
        if level(&values) == 8.0 {
            assert!(values.unsaved);
            values = watcher.next_values().await;
        }
        assert_eq!((level(&values), values.unsaved), (7.0, false));
    }

    backend.act("/animations/turn_off/").await;
    for watcher in &mut watchers {
        assert_eq!(watcher.next().await.playing.unwrap().animation, None);
        watcher.assert_silent().await;
    }
    backend.stop().await;
}

#[actix_web::test]
async fn resetting_restores_the_saved_values_for_everyone() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    install_plugin(&dir, &backend).await;
    switch_to_plugin(&backend).await;
    ok("set", set(&backend, json!({ "level": 7.0 })).await);
    let mut watcher = Watcher::connect(&backend).await;
    assert!(watcher.next().await.playing.unwrap().unsaved);

    backend.act("/params/reset/").await;

    let mut values = watcher.next_values().await;
    if values.unsaved {
        values = watcher.next_values().await;
    }
    assert_eq!(values.values["level"].number(), Some(50.0));
    assert!(!values.unsaved);
    backend.stop().await;
}

#[actix_web::test]
async fn a_change_keeps_the_values_it_does_not_mention() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    install_plugin(&dir, &backend).await;
    switch_to_plugin(&backend).await;

    // The plugin keeps whatever it is given.
    ok("set", set(&backend, json!({ "other": 1.0 })).await);
    ok("set", set(&backend, json!({ "level": 2.0 })).await);

    let values = backend.read("/params/").await["animation"]["values"].clone();
    assert_eq!(values["other"].as_f64(), Some(1.0));
    assert_eq!(values["level"].as_f64(), Some(2.0));
    backend.stop().await;
}

#[actix_web::test]
async fn requests_for_an_animation_not_playing_anymore_are_refused() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    install_plugin(&dir, &backend).await;
    switch_to_plugin(&backend).await;
    let mut watcher = Watcher::connect(&backend).await;
    watcher.next().await;

    let other = json!({ "animation_id": "io.test.other", "values": { "level": 1.0 } });
    for path in ["/params/", "/params/save/", "/params/reset/"] {
        assert_eq!(
            backend.post_json(path, other.clone()).await.0,
            412,
            "{path}"
        );
    }

    watcher.assert_silent().await;
    backend.stop().await;
}

/// Reads updates until nothing comes, and returns the last points and whether the captures changed.
async fn drain(watcher: &mut Watcher) -> (Option<PointsInUse>, bool) {
    let (mut points, mut captures) = (None, false);
    while let Ok(update) = timeout(Duration::from_millis(200), watcher.read()).await {
        points = update.points.or(points);
        captures |= update.captures.is_some();
    }
    (points, captures)
}

#[actix_web::test]
async fn new_points_and_captures_are_announced_to_everyone() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let mut watchers = [
        Watcher::connect(&backend).await,
        Watcher::connect(&backend).await,
    ];
    for watcher in &mut watchers {
        watcher.next().await;
    }

    let session = backend.capture_tree().await;
    let base = format!("/capture/sessions/{session}");
    for watcher in &mut watchers {
        assert_eq!(drain(watcher).await, (None, true));
    }
    // Reading changes nothing for others, although the positions are computed.
    backend.read(&format!("{base}/result/")).await;
    assert_eq!(drain(&mut watchers[0]).await, (None, false));

    let mut revisions = vec![];
    for _ in 0..2 {
        backend.act(&format!("{base}/apply/")).await;
        for watcher in &mut watchers {
            let (points, captures) = drain(watcher).await;
            let points = points.unwrap();
            assert_eq!(points.session.as_ref(), Some(&session));
            assert_eq!(points, backend.points.in_use());
            assert!(captures);
            revisions.push(points.revision);
        }
    }
    // Applied before by the harness.
    assert_eq!(revisions, [2, 2, 3, 3]);

    let rejected = backend
        .post_json(
            &format!("{base}/views/front/reject/"),
            json!({ "attempt": 1, "lights": [0] }),
        )
        .await;
    ok("reject", rejected);
    assert_eq!(drain(&mut watchers[0]).await, (None, true));
    for action in ["archive", "unarchive", "delete"] {
        let other = backend.create("2d", 1).await;
        let other = format!("/capture/sessions/{other}");
        backend.act(&format!("{other}/release/")).await;
        drain(&mut watchers[0]).await;
        backend.act(&format!("{other}/{action}/")).await;
        assert_eq!(drain(&mut watchers[0]).await, (None, true), "{action}");
    }

    // The points are the same ones after a restart.
    backend.stop().await;
    let backend = Backend::start(&dir).await;
    let update = Watcher::connect(&backend).await.next().await;
    let points = update.points.unwrap();
    assert_eq!((points.revision, points.session), (3, Some(session)));
    backend.stop().await;
}

#[actix_web::test]
async fn pictures_are_not_announced() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let mut watcher = Watcher::connect(&backend).await;
    watcher.next().await;
    let session = backend.create("2d", 2).await;
    let view = format!("/capture/sessions/{session}/views/front");
    backend.act(&format!("{view}/start/")).await;
    assert_eq!(drain(&mut watcher).await, (None, true));

    backend.act(&format!("{view}/lights/0/skip/")).await;
    watcher.assert_silent().await;

    backend
        .act(&format!("/capture/sessions/{session}/release/"))
        .await;
    assert_eq!(drain(&mut watcher).await, (None, true));
    backend.stop().await;
}

#[actix_web::test]
async fn the_playlist_playing_comes_together_with_its_animation() {
    let test = Test::new().await;
    let backend = &test.backend;
    let mut watcher = Watcher::connect(backend).await;
    let first = watcher.next().await;
    assert_eq!(first.program, Some(Program::default()));
    let mut playlists = first.playlists.unwrap();

    // Only the list of playlists changes.
    let playlist = test.create(&entries(&[1.0, 2.0])).await;
    let update = watcher.next().await;
    assert!(update.playlists.unwrap() > playlists);
    playlists = update.playlists.unwrap();
    assert_eq!((update.playing, update.program), (None, None));

    // Every entry comes in the same message as its animation.
    test.play(&playlist).await;
    for expected in [1, 2] {
        let update = watcher.next().await;
        let animation = update.playing.unwrap().animation.unwrap();
        assert_eq!(animation.values["level"].number(), Some(expected as f64));
        let playing = update.program.unwrap().playlist.unwrap();
        assert_eq!((playing.position, playing.seconds_left), (expected, 60));
        assert_eq!(update.playlists, None);
        test.pass(30);
        watcher.assert_silent().await;
        if expected == 1 {
            test.pass(30);
        }
    }

    // Pausing isn't about the animation.
    for (path, paused) in [("pause", true), ("continue", false)] {
        backend.act(&format!("/program/{path}/")).await;
        let update = watcher.next().await;
        assert_eq!((update.playing, update.values), (None, None));
        let playing = update.program.unwrap().playlist.unwrap();
        assert_eq!((playing.paused, playing.seconds_left), (paused, 30));
    }

    // Nor is a change of the playlist.
    let mut body = with_entries(&playlist, playlist["entries"].as_array().unwrap());
    body["name"] = "Morning".into();
    let playlist = test.replace(&playlist, body).await;
    let (mut name, mut revision) = (None, None);
    while name.is_none() || revision.is_none() {
        let update = watcher.next().await;
        assert_eq!(update.playing, None);
        name = update.program.map(|p| p.playlist.unwrap().name).or(name);
        revision = update.playlists.or(revision);
    }
    assert_eq!(name.unwrap(), "Morning");
    assert!(revision.unwrap() > playlists);

    // Keeping changed values in the entry makes them saved ones.
    ok("set", set(backend, json!({ "level": 7.0 })).await);
    assert!(watcher.next_values().await.unsaved);
    let entry = &playlist["entries"][1]["id"];
    let path = format!("/playlists/{}/entries/{entry}/values/", playlist["id"]);
    let values = json!({ "values": { "level": 7.0 } });
    ok("keep", backend.put_json(&path, values).await);
    let mut saved = None;
    while saved.is_none() {
        saved = watcher.next().await.values;
    }
    assert!(!saved.unwrap().unsaved);

    // Picking an animation ends it.
    switch_to_plugin(backend).await;
    let update = watcher.next().await;
    assert!(update.playing.unwrap().animation.is_some());
    assert_eq!(update.program, Some(Program::default()));
    // Without a playlist, there is nothing to say about it.
    backend.act("/animations/turn_off/").await;
    let update = watcher.next().await;
    assert!(update.playing.is_some());
    assert_eq!(update.program, None);
    test.stop().await;
}

/// Entries whose animation is removed can't be played.
#[actix_web::test]
async fn other_animations_announce_the_playlists_too() {
    let test = Test::new().await;
    let mut watcher = Watcher::connect(&test.backend).await;
    watcher.next().await;
    test.backend.act("/animations/discover/").await;
    let update = watcher.next().await;
    assert!(update.animations.is_some() && update.playlists.is_some());
    test.stop().await;
}
