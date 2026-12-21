//! The translations of the animations, read from their CRAB files.

use std::path::{Path, PathBuf};

use actix_web::{
    App,
    test::{TestRequest, call_and_read_body_json, init_service},
    web,
};
use animation_api::plugin_config::{PluginConfig, PluginManifest};
use rustmas_animator::ControllerConfig;
use webapi_model::AnimationTranslationsResponse;

use crate::{
    animations,
    config::{CaptureConfig, RustmasConfig},
    db::SharedDbConnection,
};

/// Writes a CRAB file for the animation `id` with the translations given.
fn crab(dir: &Path, id: &str, translations: &[(&str, &str)]) -> PluginConfig {
    let plugin_dir = dir.join(id);
    let locales = plugin_dir.join("locales");
    std::fs::create_dir_all(&locales).unwrap();
    let manifest = serde_json::json!({
        "id": id, "display_name": id, "author": "test", "api_version": "0.9",
        "version": "1.0", "tags": [],
    });
    std::fs::write(plugin_dir.join("manifest.json"), manifest.to_string()).unwrap();
    std::fs::write(plugin_dir.join("plugin.wasm"), "not wasm").unwrap();
    for (language, source) in translations {
        std::fs::write(locales.join(format!("{language}.ftl")), source).unwrap();
    }
    let path = dir.join(format!("{id}.crab"));
    animation_wrapper::wrap::wrap_plugin(
        &path,
        plugin_dir.join("plugin.wasm"),
        plugin_dir.join("manifest.json"),
        Some(&locales),
    )
    .unwrap();
    PluginConfig {
        manifest: serde_json::from_value::<PluginManifest>(manifest).unwrap(),
        path,
    }
}

#[actix_web::test]
async fn translations_come_in_the_closest_language() {
    let dir = std::env::temp_dir().join(format!("rustmas-translations-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let points_path = dir.join("lights.csv");
    std::fs::write(&points_path, "0,0,0\n").unwrap();
    let config = RustmasConfig {
        database_path: "sqlite::memory:".into(),
        controller: ControllerConfig {
            points_path,
            lights: Vec::new(),
            plugin_path: PathBuf::from(&dir),
        },
        capture: CaptureConfig::default(),
        server: Default::default(),
    };
    let db = SharedDbConnection::from_config(&config).await.unwrap();
    let storage = animations::Storage::new(db.clone());
    for plugin in [
        crab(
            &dir,
            "both",
            &[
                ("pl", "animation-name = Oba\n"),
                ("de", "animation-name = Beide\n"),
            ],
        ),
        crab(&dir, "german", &[("de", "animation-name = Deutsch\n")]),
        crab(&dir, "none", &[]),
    ] {
        storage.install(&plugin).await.unwrap();
    }
    // A registered file that is gone is left out.
    let mut gone = crab(&dir, "gone", &[("pl", "animation-name = Nie ma\n")]);
    std::fs::remove_file(&gone.path).unwrap();
    gone.path = dir.join("gone.crab");
    storage.install(&gone).await.unwrap();

    let logic = animations::Logic::from(db, &config, Default::default()).unwrap();
    let app = init_service(
        App::new()
            .app_data(web::Data::new(logic))
            .service(animations::service()),
    )
    .await;
    let get = async |language: &str| -> AnimationTranslationsResponse {
        let request = TestRequest::get()
            .uri(&format!("/animations/translations/?language={language}"))
            .to_request();
        call_and_read_body_json(&app, request).await
    };

    let polish = get("pl-PL").await;
    assert_eq!(polish.animations.len(), 1);
    assert_eq!(polish.animations["both"].language, "pl");
    assert_eq!(polish.animations["both"].source, "animation-name = Oba\n");

    let german = get("de").await;
    let mut ids: Vec<_> = german.animations.keys().cloned().collect();
    ids.sort();
    assert_eq!(ids, ["both", "german"]);

    assert!(get("en").await.animations.is_empty());

    std::fs::remove_dir_all(&dir).unwrap();
}
