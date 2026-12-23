//! What a restarted backend continues with.

use std::{collections::HashMap, fs};

use animation_api::schema::{EnumOption, ParameterSchema, ParameterValue, ValueSchema};
use events::event_generator::EventGenerator;
use serde_json::{Value, json};

use crate::capture::tests::{
    apply::{PLUGIN_ID, install_plugin, switch_to_plugin},
    harness::{Backend, Options, TestDir, eventually, ok},
};

async fn restart(backend: Backend, dir: &TestDir) -> Backend {
    backend.stop().await;
    Backend::start(dir).await
}

async fn set_level(backend: &Backend, level: f64) {
    let body = json!({ "values": { "level": level } });
    ok("set", backend.post_json("/params/", body).await);
}

async fn level(backend: &Backend) -> Value {
    backend.read("/params/").await["animation"]["values"]["level"].clone()
}

async fn playing(backend: &Backend) -> Value {
    backend.read("/animations/list/").await["current_animation_id"].clone()
}

/// Whether the values of the animation differ from the saved ones, as clients see it.
async fn unsaved(backend: &Backend) -> bool {
    backend
        .state
        .subscribe()
        .borrow()
        .since(None)
        .playing
        .unwrap()
        .unsaved
}

#[actix_web::test]
async fn the_animation_continues_with_its_unsaved_values() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    install_plugin(&dir, &backend).await;
    switch_to_plugin(&backend).await;
    set_level(&backend, 7.0).await;

    let backend = restart(backend, &dir).await;

    assert_eq!(playing(&backend).await, PLUGIN_ID);
    assert_eq!(level(&backend).await, 7.0);
    assert!(unsaved(&backend).await);
    eventually(|| async { backend.observer.last().iter().any(|color| color.r == 9) }).await;

    // Nothing has changed since, so the next restart does the same.
    let backend = restart(backend, &dir).await;
    assert_eq!(level(&backend).await, 7.0);

    // The saved values are still there.
    backend.act("/params/reset/").await;
    assert_eq!(level(&backend).await, 50.0);
    let backend = restart(backend, &dir).await;
    assert_eq!(level(&backend).await, 50.0);
    assert!(!unsaved(&backend).await);
    backend.stop().await;
}

#[actix_web::test]
async fn changes_are_stored_without_a_clean_shutdown() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    install_plugin(&dir, &backend).await;
    switch_to_plugin(&backend).await;
    set_level(&backend, 7.0).await;

    // The first backend keeps running.
    let db = crate::db::SharedDbConnection::from_config(&backend.config)
        .await
        .unwrap();
    let storage = super::Storage::new(db);
    eventually(|| async {
        let stored = storage.fetch_playing().await.unwrap();
        stored.is_some_and(|(id, values)| {
            id == PLUGIN_ID && values["level"] == ParameterValue::Number(7.0)
        })
    })
    .await;
    backend.stop().await;
}

#[actix_web::test]
async fn lights_turned_off_stay_off() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    install_plugin(&dir, &backend).await;
    switch_to_plugin(&backend).await;
    let backend = restart(backend, &dir).await;
    assert_eq!(playing(&backend).await, PLUGIN_ID);
    backend.act("/animations/turn_off/").await;

    let backend = restart(backend, &dir).await;

    assert_eq!(playing(&backend).await, Value::Null);
    backend.stop().await;
}

#[actix_web::test]
async fn values_which_do_not_fit_the_schema_are_replaced() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    install_plugin(&dir, &backend).await;
    switch_to_plugin(&backend).await;
    // As if the plugin had had other parameters.
    let body = json!({ "values": { "level": "high", "gone": 1.0 } });
    ok("set", backend.post_json("/params/", body).await);

    let backend = restart(backend, &dir).await;

    let values = backend.read("/params/").await["animation"]["values"].clone();
    assert_eq!(values, json!({ "level": 50.0 }));
    backend.stop().await;
}

#[actix_web::test]
async fn an_animation_which_cannot_start_gets_another_chance() {
    let dir = TestDir::new();
    let backend = Backend::start(&dir).await;
    let plugin = install_plugin(&dir, &backend).await;
    switch_to_plugin(&backend).await;
    set_level(&backend, 7.0).await;
    let hidden = plugin.with_extension("hidden");
    fs::rename(&plugin, &hidden).unwrap();

    let backend = restart(backend, &dir).await;
    assert_eq!(playing(&backend).await, Value::Null);

    fs::rename(&hidden, &plugin).unwrap();
    let backend = restart(backend, &dir).await;
    assert_eq!(playing(&backend).await, PLUGIN_ID);
    assert_eq!(level(&backend).await, 7.0);

    // Unless the lights are turned off meanwhile.
    fs::rename(&plugin, &hidden).unwrap();
    let backend = restart(backend, &dir).await;
    backend.act("/animations/turn_off/").await;
    fs::rename(&hidden, &plugin).unwrap();
    let backend = restart(backend, &dir).await;
    assert_eq!(playing(&backend).await, Value::Null);
    backend.stop().await;
}

/// Listens to one of the devices connected; the first one is the default.
struct Microphone {
    connected: &'static [&'static str],
    device: String,
}

impl EventGenerator for Microphone {
    fn get_name(&self) -> &str {
        "Microphone"
    }

    fn get_schema(&self) -> Vec<ParameterSchema> {
        let values = self
            .connected
            .iter()
            .map(|&device| EnumOption {
                name: device.into(),
                description: None,
                value: device.into(),
            })
            .collect();
        vec![ParameterSchema {
            id: "device".into(),
            name: "Device".into(),
            description: None,
            value: ValueSchema::Enum { values },
        }]
    }

    fn get_parameters(&self) -> HashMap<String, ParameterValue> {
        let device = ParameterValue::EnumOption(self.device.clone());
        HashMap::from([("device".into(), device)])
    }

    fn set_parameters(
        &mut self,
        parameters: &HashMap<String, ParameterValue>,
    ) -> Result<(), serde_json::Error> {
        if let ParameterValue::EnumOption(device) = &parameters["device"] {
            self.device = device.clone();
        }
        Ok(())
    }
}

/// A backend with two event generators, of which only `first` is ever changed.
async fn with_microphones(dir: &TestDir, connected: &'static [&'static str]) -> Backend {
    let event_generators = ["first", "second"]
        .into_iter()
        .map(|id| {
            let microphone = Microphone {
                connected,
                device: connected[0].into(),
            };
            (id.into(), Box::new(microphone) as Box<dyn EventGenerator>)
        })
        .collect();
    let options = Options {
        event_generators,
        ..Options::default()
    };
    Backend::start_with(dir, options).await
}

/// The devices of both event generators, as clients see them.
fn devices(backend: &Backend) -> [String; 2] {
    let state = backend.state.subscribe();
    let generators = state.borrow().since(None).event_generators.unwrap();
    [0, 1].map(|i| match &generators[i].values["device"] {
        ParameterValue::EnumOption(device) => device.clone(),
        other => panic!("not a device: {other:?}"),
    })
}

#[actix_web::test]
async fn changed_event_generators_keep_their_parameters() {
    let dir = TestDir::new();
    let backend = with_microphones(&dir, &["built-in", "usb"]).await;
    let body = json!({ "event_generators": { "first": { "device": "usb" } } });
    ok("set", backend.post_json("/events/values/", body).await);
    backend.stop().await;

    // The one which wasn't changed follows its default.
    let backend = with_microphones(&dir, &["headset", "built-in", "usb"]).await;
    assert_eq!(devices(&backend), ["usb", "headset"]);
    backend.stop().await;

    // A missing device is replaced only for the time being.
    let backend = with_microphones(&dir, &["built-in"]).await;
    assert_eq!(devices(&backend), ["built-in", "built-in"]);
    backend.stop().await;
    let backend = with_microphones(&dir, &["built-in", "usb"]).await;
    assert_eq!(devices(&backend), ["usb", "built-in"]);
    backend.stop().await;
}
