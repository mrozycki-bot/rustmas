//! Following the schedule, with a clock which the tests move.

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use webapi_model::{
    schedule::Scheduled,
    state::{Program, StopReason},
};

use super::tests::{CRASHING, OTHER, Test, entries, level, program, state};
use crate::capture::tests::{
    apply::PLUGIN_ID,
    harness::{eventually, ok},
};

/// On Wednesday 30 December 2026, or later if the hour is above 23, in Warsaw.
fn at(hour: i64) -> DateTime<Utc> {
    let midnight: DateTime<Utc> = "2026-12-29T23:00:00Z".parse().unwrap();
    midnight + chrono::Duration::hours(hour)
}

fn rule(plays: Value, start: &str, end: &str) -> Value {
    let days = [
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ];
    json!({
        "enabled": true, "plays": plays, "start": { "time": start }, "end": { "time": end },
        "repeats": { "kind": "weekly", "days": days },
    })
}

fn playlist(playlist: &Value) -> Value {
    json!({ "kind": "playlist", "playlist_id": playlist["id"] })
}

fn animation(id: &str) -> Value {
    json!({ "kind": "animation", "animation_id": id })
}

fn schedule(test: &Test) -> Program {
    state(&test.backend).program.unwrap()
}

/// Hour and what plays of the next change.
fn next_change(test: &Test) -> Option<(i64, Option<Scheduled>)> {
    let next = schedule(test).next_change?;
    Some(((next.timestamp - at(0).timestamp()) / 3600, next.plays))
}

impl Test {
    async fn schedule(&self, rules: &[Value]) {
        let revision = self.backend.read("/schedule/").await["revision"].clone();
        let body = json!({ "revision": revision, "rules": rules });
        ok("schedule", self.backend.put_json("/schedule/", body).await);
    }

    async fn follow(&self, followed: bool) {
        let body = json!({ "followed": followed });
        let path = "/schedule/follow/";
        ok("follow", self.backend.post_json(path, body).await);
    }

    /// A playlist from 16:00 to 20:00 and an animation from there to 22:00, at noon.
    async fn evening() -> (Self, Value) {
        let test = Self::at(at(12)).await;
        let playlist = test.create(&entries(&[1.0, 2.0])).await;
        test.schedule(&[
            rule(self::playlist(&playlist), "16:00", "20:00"),
            rule(animation(OTHER), "20:00", "22:00"),
        ])
        .await;
        (test, playlist)
    }

    /// Sets the clock forward as time passes.
    fn until(&self, hour: i64) {
        let now = crate::clock::Clock::now(&*self.clock);
        self.clock.advance((at(hour) - now).to_std().unwrap());
    }

    async fn expect_dark(&self) {
        eventually(|| async { level(&self.backend).is_none() && program(&self.backend).is_none() })
            .await;
    }

    /// Nothing changes, although there was time for it.
    async fn stays(&self, expected: Option<f64>) {
        self.settle().await;
        assert_eq!(level(&self.backend), expected);
    }
}

#[actix_web::test]
async fn windows_start_and_end() {
    let (test, playlist) = Test::evening().await;
    let id = playlist["id"].as_u64().unwrap();
    let evening = Scheduled::Playlist { playlist_id: id };
    let other = Scheduled::Animation {
        animation_id: OTHER.into(),
    };
    test.stays(None).await;
    assert!(schedule(&test).scheduled);
    assert!(!schedule(&test).held);
    assert_eq!(next_change(&test), Some((16, Some(evening.clone()))));
    assert_eq!(schedule(&test).next_change.unwrap().at, "2026-12-30T16:00");

    test.until(16);
    test.expect_level(1.0).await;
    assert_eq!(program(&test.backend).unwrap().playlist_id, id);
    assert_eq!(next_change(&test), Some((20, Some(other))));

    test.until(20);
    // The values of the animation, not those of an entry.
    test.expect_level(50.0).await;
    assert_eq!(program(&test.backend), None);
    assert_eq!(next_change(&test), Some((22, None)));

    test.until(22);
    test.expect_dark().await;
    assert_eq!(next_change(&test), Some((40, Some(evening))));

    test.until(40);
    test.expect_level(1.0).await;
    assert!(!schedule(&test).held);
    test.stop().await;
}

#[actix_web::test]
async fn an_animation_plays_with_its_saved_values() {
    let test = Test::at(at(12)).await;
    test.switch(OTHER).await;
    let set = json!({ "values": { "level": 7.0 } });
    ok("set", test.backend.post_json("/params/", set).await);
    test.backend.act("/params/save/").await;
    test.schedule(&[rule(animation(OTHER), "16:00", "20:00")])
        .await;
    test.expect_dark().await;

    test.until(16);
    test.expect_level(7.0).await;
    assert!(!state(&test.backend).playing.unwrap().unsaved);

    // Changing it doesn't start it again.
    let set = json!({ "values": { "level": 8.0 } });
    ok("set", test.backend.post_json("/params/", set).await);
    test.stays(Some(8.0)).await;
    assert!(!schedule(&test).held);
    test.stop().await;
}

#[actix_web::test]
async fn the_same_playlist_goes_on_without_starting_again() {
    let test = Test::at(at(12)).await;
    let playlist = test.create(&entries(&[1.0, 2.0])).await;
    test.schedule(&[
        rule(self::playlist(&playlist), "11:00", "14:00"),
        rule(self::playlist(&playlist), "13:00", "20:00"),
    ])
    .await;
    test.expect_level(1.0).await;
    test.backend.act("/program/next/").await;
    test.backend.act("/program/pause/").await;

    for hour in [13, 14] {
        test.until(hour);
        test.stays(Some(2.0)).await;
    }
    assert!(program(&test.backend).unwrap().paused);
    assert!(!schedule(&test).held);
    test.until(20);
    test.expect_dark().await;
    test.stop().await;
}

#[actix_web::test]
async fn changes_by_hand_hold_until_the_next_change() {
    let (test, playlist) = Test::evening().await;
    let mine = test.create(&entries(&[5.0])).await;

    // With the lights off.
    test.switch(PLUGIN_ID).await;
    assert!(schedule(&test).held);
    assert_eq!(next_change(&test).unwrap().0, 16);
    test.until(15);
    test.stays(Some(50.0)).await;
    test.until(16);
    test.expect_level(1.0).await;
    assert!(!schedule(&test).held);

    // Another playlist.
    test.play(&mine).await;
    assert!(schedule(&test).held);
    test.until(19);
    test.stays(Some(5.0)).await;
    test.until(20);
    test.expect_level(50.0).await;
    assert!(!schedule(&test).held);

    // The lights off.
    test.backend.act("/animations/turn_off/").await;
    assert!(schedule(&test).held);
    test.until(21);
    test.stays(None).await;
    test.backend.act("/schedule/return/").await;
    test.expect_level(50.0).await;
    assert!(!schedule(&test).held);

    // What is due anyway doesn't hold, and ends a hold.
    test.until(41);
    test.expect_level(1.0).await;
    test.play(&playlist).await;
    assert!(!schedule(&test).held);
    test.play(&mine).await;
    assert!(schedule(&test).held);
    test.play(&playlist).await;
    assert!(!schedule(&test).held);
    test.stop().await;
}

#[actix_web::test]
async fn going_through_the_playlist_doesnt_hold() {
    let (test, _) = Test::evening().await;
    test.until(16);
    test.expect_level(1.0).await;

    for action in ["next", "pause", "continue", "previous"] {
        test.backend.act(&format!("/program/{action}/")).await;
        assert!(!schedule(&test).held, "{action}");
    }
    let set = json!({ "values": { "level": 9.0 } });
    ok("set", test.backend.post_json("/params/", set).await);
    assert!(!schedule(&test).held);
    test.stays(Some(9.0)).await;
    test.stop().await;
}

#[actix_web::test]
async fn without_a_next_change_it_holds_until_ended() {
    let test = Test::at(at(12)).await;
    let playlist = test.create(&entries(&[1.0])).await;
    test.schedule(&[rule(self::playlist(&playlist), "00:00", "00:00")])
        .await;
    test.expect_level(1.0).await;

    test.switch(OTHER).await;
    assert!(schedule(&test).held);
    assert_eq!(next_change(&test), None);
    test.until(24 * 30);
    test.stays(Some(50.0)).await;

    test.backend.act("/schedule/return/").await;
    test.expect_level(1.0).await;
    test.stop().await;
}

#[actix_web::test]
async fn changes_of_the_schedule_apply_at_once_unless_held() {
    let (test, playlist) = Test::evening().await;
    let now = |plays: Value| rule(plays, "10:00", "14:00");

    test.schedule(&[now(animation(OTHER))]).await;
    test.expect_level(50.0).await;
    test.schedule(&[now(self::playlist(&playlist))]).await;
    test.expect_level(1.0).await;

    test.backend.act("/animations/turn_off/").await;
    test.schedule(&[rule(animation(OTHER), "10:00", "13:00")])
        .await;
    test.stays(None).await;
    // Until the next change of the schedule as it is now.
    assert!(schedule(&test).held);
    assert_eq!(next_change(&test), Some((13, None)));
    // This is what was chosen by hand.
    test.schedule(&[rule(animation(OTHER), "16:00", "17:00")])
        .await;
    assert!(!schedule(&test).held);
    test.stop().await;
}

#[actix_web::test]
async fn the_lights_are_left_alone_without_a_schedule_to_follow() {
    let (test, _) = Test::evening().await;
    test.until(17);
    test.expect_level(1.0).await;

    test.follow(false).await;
    assert!(!schedule(&test).scheduled);
    assert_eq!(next_change(&test), None);
    test.until(23);
    eventually(|| async { level(&test.backend).is_some() }).await;
    test.switch(OTHER).await;
    assert!(!schedule(&test).held);
    test.stays(Some(50.0)).await;

    test.follow(true).await;
    test.expect_dark().await;

    // Without any rule which is on, nothing is scheduled.
    let mut off = rule(animation(OTHER), "16:00", "20:00");
    off["enabled"] = false.into();
    test.schedule(&[off]).await;
    assert!(!schedule(&test).scheduled);
    test.switch(OTHER).await;
    test.stays(Some(50.0)).await;
    assert!(!schedule(&test).held);
    test.stop().await;
}

#[actix_web::test]
async fn it_follows_the_clock_when_it_is_set() {
    let (test, _) = Test::evening().await;
    // As a Raspberry Pi which gets the time from the network after it has started.
    test.clock.set(at(-24 * 365));
    test.settle().await;
    test.clock.set(at(17));
    test.expect_level(1.0).await;

    test.clock.set(at(12));
    test.expect_dark().await;
    assert_eq!(next_change(&test).unwrap().0, 16);
    test.clock.set(at(21));
    test.expect_level(50.0).await;

    // Chosen while the clock was a year ahead.
    test.clock.set(at(24 * 365 + 17));
    test.expect_level(1.0).await;
    test.switch(PLUGIN_ID).await;
    test.clock.set(at(17));
    test.stays(Some(50.0)).await;
    assert!(schedule(&test).held);
    assert_eq!(next_change(&test).unwrap().0, 20);
    test.until(20);
    eventually(|| async { !schedule(&test).held }).await;
    test.stop().await;
}

#[actix_web::test]
async fn after_a_restart_it_goes_on_where_it_was() {
    let (test, _) = Test::evening().await;
    test.until(16);
    test.expect_level(1.0).await;
    test.backend.act("/program/next/").await;
    test.pass(20);

    // The same playlist is due.
    let test = test.restart().await;
    let playing = program(&test.backend).unwrap();
    assert_eq!((playing.position, playing.seconds_left), (2, 40));
    test.stays(Some(2.0)).await;
    assert!(!schedule(&test).held);

    // Something else is due by now.
    let test = {
        let Test {
            dir,
            backend,
            clock,
        } = test;
        backend.stop().await;
        clock.advance(std::time::Duration::from_secs(4 * 3600));
        Test::start_again(dir, clock).await
    };
    test.expect_level(50.0).await;
    assert_eq!(program(&test.backend), None);
    test.stop().await;
}

#[actix_web::test]
async fn a_hold_survives_a_restart_until_it_is_over() {
    let (test, _) = Test::evening().await;
    test.until(16);
    test.expect_level(1.0).await;
    test.switch(PLUGIN_ID).await;

    let test = test.restart().await;
    assert_eq!(level(&test.backend), Some(50.0));
    test.stays(Some(50.0)).await;
    assert!(schedule(&test).held);
    assert_eq!(next_change(&test).unwrap().0, 20);

    // Turned off by hand.
    test.backend.act("/animations/turn_off/").await;
    let test = test.restart().await;
    test.stays(None).await;
    assert!(schedule(&test).held);

    let Test {
        dir,
        backend,
        clock,
    } = test;
    backend.stop().await;
    clock.set(at(41));
    let test = Test::start_again(dir, clock).await;
    test.expect_level(1.0).await;
    assert!(!schedule(&test).held);
    test.stop().await;
}

#[actix_web::test]
async fn what_ended_while_the_backend_was_off_doesnt_come_back() {
    let (test, _) = Test::evening().await;
    test.until(16);
    test.expect_level(1.0).await;
    let Test {
        dir,
        backend,
        clock,
    } = test;
    backend.stop().await;
    clock.set(at(23));
    let test = Test::start_again(dir, clock).await;
    test.stays(None).await;
    assert_eq!(program(&test.backend), None);

    // Not even if the schedule isn't followed anymore.
    test.follow(false).await;
    let test = test.restart().await;
    test.stays(None).await;
    test.stop().await;
}

#[actix_web::test]
async fn a_capture_goes_first() {
    let (test, _) = Test::evening().await;
    test.until(16);
    test.expect_level(1.0).await;
    let session = test.backend.create("2d", 1).await;

    test.until(20);
    test.stays(Some(1.0)).await;
    assert!(program(&test.backend).unwrap().waiting);
    assert_eq!(next_change(&test).unwrap().0, 22);
    // This is no change of what plays.
    test.backend.act("/schedule/return/").await;

    let release = format!("/capture/sessions/{session}/release/");
    test.backend.act(&release).await;
    test.expect_level(50.0).await;
    assert_eq!(program(&test.backend), None);

    // The end of the last window.
    let session = test.backend.create("2d", 1).await;
    test.until(22);
    test.stays(Some(50.0)).await;
    let release = format!("/capture/sessions/{session}/release/");
    test.backend.act(&release).await;
    test.expect_dark().await;
    test.stop().await;
}

#[actix_web::test]
async fn what_cant_be_played_is_tried_again_only_now_and_then() {
    let test = Test::at(at(12)).await;
    let empty = test.create(&[]).await;
    test.schedule(&[
        rule(animation(OTHER), "11:00", "13:00"),
        rule(playlist(&empty), "13:00", "15:00"),
        rule(animation(CRASHING), "15:00", "17:00"),
    ])
    .await;
    test.expect_level(50.0).await;

    // What isn't due anymore ends anyway.
    test.until(13);
    test.expect_dark().await;
    let body = json!({
        "revision": empty["revision"], "name": "Evening", "shuffle": false,
        "entries": entries(&[3.0]),
    });
    test.replace(&empty, body).await;
    test.pass(200);
    test.stays(None).await;
    test.pass(100);
    test.expect_level(3.0).await;

    test.until(15);
    let stopped = || state(&test.backend).playing.unwrap().stopped;
    eventually(|| async { stopped().is_some() }).await;
    assert_eq!(stopped().unwrap().reason, StopReason::Crashed);
    let revision = || state(&test.backend).revision;
    test.settle().await;
    let before = revision();
    test.settle().await;
    assert_eq!(revision(), before);
    test.pass(300);
    eventually(|| async { revision() > before }).await;
    assert!(!schedule(&test).held);
    test.stop().await;
}
