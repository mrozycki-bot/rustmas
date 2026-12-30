//! The API of the schedule. How it is followed: `crate::program::schedule_tests`.

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::{
    capture::tests::{
        apply::PLUGIN_ID,
        harness::{assert_error, ok},
    },
    program::tests::{Test, entries},
};

/// Wednesday, 12:00 in Warsaw.
fn noon() -> DateTime<Utc> {
    "2026-12-30T11:00:00Z".parse().unwrap()
}

fn rule(plays: Value, start: &str, end: &str) -> Value {
    let days = ["monday", "wednesday", "friday"];
    json!({
        "enabled": true, "plays": plays,
        "start": { "time": start }, "end": { "time": end, "range_minutes": 0 },
        "repeats": { "kind": "weekly", "days": days },
    })
}

fn playlist(id: &Value) -> Value {
    json!({ "kind": "playlist", "playlist_id": id })
}

fn animation(id: &str) -> Value {
    json!({ "kind": "animation", "animation_id": id })
}

async fn replace(test: &Test, revision: u64, rules: &[Value]) -> (u16, Value) {
    let body = json!({ "revision": revision, "rules": rules });
    test.backend.put_json("/schedule/", body).await
}

#[actix_web::test]
async fn the_schedule_is_stored() {
    let test = Test::at(noon()).await;
    let evening = test.create(&entries(&[1.0])).await;
    assert_eq!(
        test.backend.read("/schedule/").await,
        json!({ "revision": 1, "followed": true, "time_zone": "Europe/Warsaw", "rules": [] })
    );

    let rules = [
        rule(playlist(&evening["id"]), "18:00", "22:00"),
        rule(animation(PLUGIN_ID), "16:00", "18:00"),
    ];
    let schedule = ok("replace", replace(&test, 1, &rules).await);
    assert_eq!(schedule["revision"], 2);
    let first = &schedule["rules"][0];
    assert_eq!(first["plays"]["playlist_id"], evening["id"]);
    assert_eq!(
        first["start"],
        json!({ "time": "18:00", "range_minutes": 0 })
    );
    assert_eq!(first["repeats"]["between"], json!(null));
    assert_eq!(schedule["rules"][1]["plays"], animation(PLUGIN_ID));
    assert_eq!(test.backend.read("/schedule/").await, schedule);

    let test = test.restart().await;
    assert_eq!(test.backend.read("/schedule/").await, schedule);
    test.stop().await;
}

#[actix_web::test]
async fn a_change_of_an_old_revision_is_refused() {
    let test = Test::at(noon()).await;
    let rules = [rule(animation(PLUGIN_ID), "16:00", "18:00")];
    ok("replace", replace(&test, 1, &rules).await);

    for revision in [0, 1, 3, u64::MAX] {
        assert_error(replace(&test, revision, &[]).await, 412);
    }
    let schedule = test.backend.read("/schedule/").await;
    assert_eq!(schedule["rules"].as_array().unwrap().len(), 1);
    ok("replace", replace(&test, 2, &[]).await);
    test.stop().await;
}

#[actix_web::test]
async fn following_can_be_switched() {
    let test = Test::at(noon()).await;
    let follow = |followed: bool| {
        let body = json!({ "followed": followed });
        test.backend.post_json("/schedule/follow/", body)
    };

    ok("off", follow(false).await);
    let test = test.restart().await;
    let schedule = test.backend.read("/schedule/").await;
    // The rules haven't changed.
    assert_eq!(
        (&schedule["followed"], &schedule["revision"]),
        (&json!(false), &json!(1))
    );
    test.stop().await;
}

#[actix_web::test]
async fn invalid_rules_are_refused_with_the_reason() {
    let test = Test::at(noon()).await;
    let mut no_days = rule(animation(PLUGIN_ID), "16:00", "18:00");
    no_days["repeats"]["days"] = json!([]);
    // Animations may come back, so this is no error.
    let missing = rule(animation("io.rustmas.gone"), "16:00", "18:00");
    let rules = [
        missing.clone(),
        no_days,
        rule(playlist(&json!(77)), "16:00", "18:00"),
    ];

    let (status, error) = replace(&test, 1, &rules).await;
    assert_eq!(status, 400);
    assert_eq!(
        error["error"],
        "rule 2: it has no days; rule 3: there is no such playlist"
    );
    assert_eq!(
        error["problems"],
        json!([{ "rule": 1, "problem": "no_days" }, { "rule": 2, "problem": "no_such_playlist" }])
    );

    let many = vec![missing.clone(); 51];
    assert_error(replace(&test, 1, &many).await, 400);
    assert_eq!(test.backend.read("/schedule/").await["revision"], 1);
    ok("replace", replace(&test, 1, &[missing]).await);
    test.stop().await;
}

#[actix_web::test]
async fn a_playlist_in_the_schedule_cant_be_deleted() {
    let test = Test::at(noon()).await;
    let evening = test.create(&entries(&[1.0])).await;
    let path = format!("/playlists/{}/", evening["id"]);
    let mut off = rule(playlist(&evening["id"]), "16:00", "18:00");
    off["enabled"] = false.into();
    ok("replace", replace(&test, 1, &[off]).await);

    assert_error(test.backend.delete(&path).await, 409);

    ok("replace", replace(&test, 2, &[]).await);
    ok("delete", test.backend.delete(&path).await);
    test.stop().await;
}

#[actix_web::test]
async fn a_preview_shows_the_times_of_the_next_days() {
    let test = Test::at(noon()).await;
    let preview = |body: Value| test.backend.post_json("/schedule/preview/", body);
    let evening = test.create(&entries(&[1.0])).await;
    let stored = rule(playlist(&evening["id"]), "16:00", "18:00");
    ok("replace", replace(&test, 1, &[stored]).await);

    let answer = ok("preview", preview(json!({})).await);
    assert_eq!(answer["now"], "2026-12-30T12:00");
    let window = |rule: usize, day: &str, start: &str, end: &str| json!({ "rule": rule, "start": format!("{day}T{start}"), "end": format!("{day}T{end}") });
    let windows: Vec<_> = ["2026-12-30", "2027-01-01", "2027-01-04"]
        .map(|day| window(0, day, "16:00", "18:00"))
        .into();
    assert_eq!(answer["windows"], json!(windows));
    assert_eq!(answer["next"], json!([windows[0]]));
    assert_eq!(answer["problems"], json!([]));

    // Rules which aren't stored, with an error, a warning and one which is off.
    let mut off = rule(animation(PLUGIN_ID), "09:00", "10:00");
    off["enabled"] = false.into();
    let rules = [
        rule(playlist(&json!(77)), "20:00", "21:00"),
        rule(animation(PLUGIN_ID), "nine", "21:00"),
        rule(animation("io.rustmas.gone"), "11:00", "13:00"),
        off,
    ];
    let answer = ok(
        "preview",
        preview(json!({ "rules": rules, "days": 1 })).await,
    );
    let kinds: Vec<_> = answer["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["rule"].as_u64().unwrap(), p["problem"].as_str().unwrap()))
        .collect();
    assert_eq!(
        kinds,
        [
            (0, "no_such_playlist"),
            (1, "invalid"),
            (2, "not_installed")
        ]
    );
    assert_eq!(
        answer["windows"],
        json!([
            window(2, "2026-12-30", "11:00", "13:00"),
            window(0, "2026-12-30", "20:00", "21:00"),
        ])
    );
    assert_eq!(answer["next"][1], json!(null));
    assert_eq!(answer["next"][3], window(3, "2027-01-01", "09:00", "10:00"));

    assert_error(preview(json!({ "days": 32 })).await, 400);
    let unchanged = test.backend.read("/schedule/").await;
    assert_eq!(unchanged["rules"].as_array().unwrap().len(), 1);
    test.stop().await;
}

#[actix_web::test]
async fn random_times_survive_a_restart() {
    let test = Test::at(noon()).await;
    let mut random = rule(animation(PLUGIN_ID), "16:00", "22:00");
    for moment in ["start", "end"] {
        random[moment]["range_minutes"] = 60.into();
    }
    ok("replace", replace(&test, 1, &[random]).await);
    let body = json!({ "days": 31 });
    let path = "/schedule/preview/";
    let before = ok("preview", test.backend.post_json(path, body.clone()).await);

    let test = test.restart().await;
    let after = ok("preview", test.backend.post_json(path, body).await);
    assert_eq!(before["windows"].as_array().unwrap().len(), 14);
    assert_eq!(before, after);
    test.stop().await;
}
