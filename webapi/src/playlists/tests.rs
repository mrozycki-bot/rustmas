//! The API of the playlists.

use serde_json::{Value, json};

use crate::capture::tests::{
    apply::{PLUGIN_ID, install_plugin},
    harness::{Backend, TestDir, assert_error, ok},
};

async fn backend(dir: &TestDir) -> Backend {
    let backend = Backend::start(dir).await;
    install_plugin(dir, &backend).await;
    backend
}

/// A new playlist with an entry of a minute for every level.
async fn create(backend: &Backend, name: &str, levels: &[f64]) -> Value {
    let entries: Vec<_> = levels.iter().map(|&level| entry(level)).collect();
    let body = json!({ "name": name, "entries": entries });
    ok("create", backend.post_json("/playlists/", body).await)
}

fn entry(level: f64) -> Value {
    json!({ "animation_id": PLUGIN_ID, "values": { "level": level }, "duration_seconds": 60 })
}

async fn list(backend: &Backend) -> Value {
    backend.read("/playlists/").await["playlists"].clone()
}

fn levels(playlist: &Value) -> Vec<f64> {
    let entries = playlist["entries"].as_array().unwrap();
    entries
        .iter()
        .map(|e| e["values"]["level"].as_f64().unwrap())
        .collect()
}

fn path(playlist: &Value) -> String {
    format!("/playlists/{}/", playlist["id"])
}

#[actix_web::test]
async fn playlists_are_created_listed_and_deleted() {
    let dir = TestDir::new();
    let backend = backend(&dir).await;
    assert_eq!(list(&backend).await, json!([]));

    let evening = create(&backend, "  Evening ", &[1.0, 2.0, 1.0]).await;
    let party = create(&backend, "Party", &[]).await;

    assert_eq!(evening["name"], "Evening");
    assert_eq!(evening["shuffle"], false);
    assert_eq!(levels(&evening), [1.0, 2.0, 1.0]);
    assert_eq!(evening["entries"][0]["available"], true);
    assert_ne!(evening["entries"][0]["id"], evening["entries"][2]["id"]);
    assert_eq!(list(&backend).await, json!([evening, party]));

    // They are still there after a restart.
    backend.stop().await;
    let backend = Backend::start(&dir).await;
    assert_eq!(list(&backend).await, json!([evening, party]));

    ok("delete", backend.delete(&path(&party)).await);
    assert_eq!(list(&backend).await, json!([evening]));
    assert_error(backend.delete(&path(&party)).await, 404);
    // Its ID isn't used again.
    assert_ne!(create(&backend, "New", &[]).await["id"], party["id"]);
    backend.stop().await;
}

#[actix_web::test]
async fn replacing_keeps_the_entries_it_names() {
    let dir = TestDir::new();
    let backend = backend(&dir).await;
    let old = create(&backend, "Evening", &[1.0, 2.0, 3.0]).await;
    let kept = |i: usize, seconds: u32| {
        let id = &old["entries"][i]["id"];
        json!({ "id": id, "animation_id": PLUGIN_ID, "duration_seconds": seconds })
    };
    let body = json!({
        "revision": old["revision"], "name": "Night", "shuffle": true,
        "entries": [kept(2, 90), entry(4.0), kept(0, 60)],
    });

    let new = ok("replace", backend.put_json(&path(&old), body.clone()).await);

    assert_eq!(
        (&new["name"], &new["shuffle"]),
        (&json!("Night"), &json!(true))
    );
    assert_eq!(levels(&new), [3.0, 4.0, 1.0]);
    assert_eq!(new["entries"][0]["id"], old["entries"][2]["id"]);
    assert_eq!(new["entries"][0]["duration_seconds"], 90);
    assert_eq!(new["entries"][2]["id"], old["entries"][0]["id"]);
    assert!(new["revision"].as_u64() > old["revision"].as_u64());

    // The client has seen neither this change nor the entry which is gone.
    let error = assert_error(backend.put_json(&path(&old), body.clone()).await, 412);
    assert!(error.contains("someone else"), "{error}");
    let mut gone = body.clone();
    gone["revision"] = new["revision"].clone();
    gone["entries"][0]["id"] = old["entries"][1]["id"].clone();
    assert_error(backend.put_json(&path(&old), gone).await, 404);
    let mut other = body.clone();
    other["revision"] = new["revision"].clone();
    other["entries"][0]["animation_id"] = "io.test.other".into();
    assert_error(backend.put_json(&path(&old), other).await, 400);
    assert_eq!(list(&backend).await, json!([new]));
    assert_error(backend.put_json("/playlists/99/", body).await, 404);
    backend.stop().await;
}

#[actix_web::test]
async fn appended_entries_get_the_saved_values_or_the_defaults() {
    let dir = TestDir::new();
    let backend = backend(&dir).await;
    let playlist = create(&backend, "Evening", &[]).await;
    let entries = format!("{}entries/", path(&playlist));
    let bare = json!({ "animation_id": PLUGIN_ID });

    let appended = ok("append", backend.post_json(&entries, bare.clone()).await);
    assert_eq!(levels(&appended), [50.0]);
    assert_eq!(appended["entries"][0]["duration_seconds"], 600);

    let body = json!({ "animation_id": PLUGIN_ID, "params": null });
    ok(
        "switch",
        backend.post_json("/animations/switch/", body).await,
    );
    let body = json!({ "values": { "level": 7.0 } });
    ok("set", backend.post_json("/params/", body).await);
    backend.act("/params/save/").await;
    ok("append", backend.post_json(&entries, bare).await);
    let appended = ok("append", backend.post_json(&entries, entry(3.0)).await);
    assert_eq!(levels(&appended), [50.0, 7.0, 3.0]);

    let missing = json!({ "animation_id": "io.test.missing" });
    assert_error(backend.post_json(&entries, missing).await, 404);
    assert_error(
        backend
            .post_json("/playlists/99/entries/", entry(1.0))
            .await,
        404,
    );
    backend.stop().await;
}

#[actix_web::test]
async fn the_values_of_one_entry_are_replaced() {
    let dir = TestDir::new();
    let backend = backend(&dir).await;
    let old = create(&backend, "Evening", &[1.0, 1.0]).await;
    let body = json!({ "values": { "level": 9.0 } });
    let values =
        |playlist: &Value, entry: &Value| format!("{}entries/{entry}/values/", path(playlist));

    let target = values(&old, &old["entries"][1]["id"]);
    let new = ok("values", backend.put_json(&target, body.clone()).await);
    assert_eq!(levels(&new), [1.0, 9.0]);
    assert_eq!(new["entries"][1]["id"], old["entries"][1]["id"]);
    assert!(new["revision"].as_u64() > old["revision"].as_u64());

    // Another playlist doesn't have that entry.
    let other = create(&backend, "Other", &[]).await;
    let target = values(&other, &old["entries"][1]["id"]);
    assert_error(backend.put_json(&target, body).await, 404);
    assert_eq!(list(&backend).await[0], new);
    backend.stop().await;
}

#[actix_web::test]
async fn invalid_playlists_are_refused() {
    let dir = TestDir::new();
    let backend = backend(&dir).await;
    let with_duration = |seconds: u32| json!([{ "animation_id": PLUGIN_ID, "values": {}, "duration_seconds": seconds }]);
    let old = create(&backend, "Evening", &[1.0]).await;
    for (name, entries) in [
        ("", json!([])),
        (" \t", json!([])),
        ("Short", with_duration(9)),
        ("Long", with_duration(86_401)),
    ] {
        let body = json!({ "name": name, "entries": entries });
        assert_error(backend.post_json("/playlists/", body).await, 400);
        let body = json!({
            "revision": old["revision"], "name": name, "shuffle": false, "entries": entries,
        });
        assert_error(backend.put_json(&path(&old), body).await, 400);
    }
    let twice =
        json!({ "id": old["entries"][0]["id"], "animation_id": PLUGIN_ID, "duration_seconds": 60 });
    let body = json!({
        "revision": old["revision"], "name": "Twice", "shuffle": false,
        "entries": [twice.clone(), twice],
    });
    assert_error(backend.put_json(&path(&old), body).await, 400);
    let mut short = entry(1.0);
    short["duration_seconds"] = 5.into();
    let entries = format!("{}entries/", path(&old));
    assert_error(backend.post_json(&entries, short).await, 400);
    assert_eq!(list(&backend).await, json!([old]));
    backend.stop().await;
}

#[actix_web::test]
async fn an_entry_whose_animation_was_removed_stays() {
    let dir = TestDir::new();
    let backend = backend(&dir).await;
    let old = create(&backend, "Evening", &[1.0]).await;
    let body = json!({ "animation_id": PLUGIN_ID });
    ok(
        "remove",
        backend.post_json("/animations/remove/", body).await,
    );

    let playlist = list(&backend).await[0].clone();
    assert_eq!(playlist["entries"][0]["available"], false);
    assert_eq!(levels(&playlist), [1.0]);

    // It survives changes of the playlist.
    let body = json!({
        "revision": old["revision"], "name": "Renamed", "shuffle": false,
        "entries": [{ "id": old["entries"][0]["id"], "animation_id": PLUGIN_ID, "duration_seconds": 20 }],
    });
    let new = ok("replace", backend.put_json(&path(&old), body).await);
    assert_eq!(levels(&new), [1.0]);

    install_plugin(&dir, &backend).await;
    assert_eq!(list(&backend).await[0]["entries"][0]["available"], true);
    backend.stop().await;
}
