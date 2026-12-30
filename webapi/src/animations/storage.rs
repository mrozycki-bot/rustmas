use std::{path::PathBuf, str::FromStr};

use animation_api::plugin_config::{PluginConfig, PluginManifest};
use anyhow::anyhow;
use log::warn;

use crate::db::SharedDbConnection;

pub struct DbAnimation {
    pub animation_id: String,
    pub path: PathBuf,
    pub manifest: PluginManifest,
}

#[derive(Debug, Clone)]
pub struct Storage {
    conn: SharedDbConnection,
}

impl Storage {
    pub fn new(conn: SharedDbConnection) -> Self {
        Self { conn }
    }

    pub async fn install(&self, config: &PluginConfig) -> anyhow::Result<()> {
        let path = config.path.to_string_lossy();
        let manifest = serde_json::to_string(&config.manifest)?;
        sqlx::query!(
            "INSERT INTO animation_plugins(id, path, manifest) VALUES ($1, $2, $3) ON CONFLICT(id) DO UPDATE SET path = excluded.path, manifest = excluded.manifest",
            config.manifest.id,
            path,
            manifest
        )
        .execute(&mut *self.conn.lock().await)
        .await?;

        Ok(())
    }

    pub async fn fetch_by_id(&self, animation_id: &str) -> anyhow::Result<Option<DbAnimation>> {
        sqlx::query!(
            "SELECT id, path, manifest FROM animation_plugins WHERE id = $1",
            animation_id
        )
        .fetch_optional(&mut *self.conn.lock().await)
        .await?
        .map(|r| {
            let manifest = serde_json::from_slice(&r.manifest)
                .map_err(|_| anyhow!("Invalid manifest for animation with id {}", r.id))?;
            Ok(DbAnimation {
                animation_id: r.id,
                path: PathBuf::from_str(&r.path).unwrap(), // Infallible, safe to unwrap
                manifest,
            })
        })
        .transpose()
    }

    pub async fn fetch_all(&self) -> anyhow::Result<Vec<DbAnimation>> {
        let animations = sqlx::query!("SELECT id, path, manifest FROM animation_plugins")
            .fetch_all(&mut *self.conn.lock().await)
            .await?
            .into_iter()
            .filter_map(|r| {
                let manifest = serde_json::from_slice(&r.manifest)
                    .inspect_err(|e| {
                        warn!(
                            "Invalid manifest for animation with id {}, skipping: {e}",
                            r.id
                        )
                    })
                    .ok()?;
                Some(DbAnimation {
                    animation_id: r.id,
                    path: PathBuf::from_str(&r.path).unwrap(), // Infallible, safe to unwrap
                    manifest,
                })
            })
            .collect();

        Ok(animations)
    }

    pub async fn delete(&self, animation_id: &str) -> anyhow::Result<String> {
        let path = sqlx::query!(
            "DELETE FROM animation_plugins WHERE id = $1 RETURNING path",
            animation_id
        )
        .fetch_one(&mut *self.conn.lock().await)
        .await?
        .path;

        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use animation_api::plugin_config::PluginApiVersion;
    use rustmas_animator::ControllerConfig;

    use super::*;
    use crate::config::{CaptureConfig, RustmasConfig};

    fn plugin(display_name: &str, path: &str) -> PluginConfig {
        PluginConfig {
            manifest: PluginManifest {
                id: "io.test.plugin".into(),
                display_name: display_name.into(),
                author: "test".into(),
                api_version: PluginApiVersion::V0_9,
                version: "1.0".into(),
                tags: vec!["3d".into(), "rainbow".into()],
                pointer_input: true,
            },
            path: path.into(),
        }
    }

    #[actix_web::test]
    async fn installing_an_existing_id_replaces_the_entry() {
        let config = RustmasConfig {
            database_path: "sqlite::memory:".into(),
            controller: ControllerConfig {
                points_path: None,
                lights: Vec::new(),
                plugin_path: PathBuf::new(),
            },
            capture: CaptureConfig::default(),
            server: Default::default(),
            schedule: Default::default(),
        };
        let storage = Storage::new(SharedDbConnection::from_config(&config).await.unwrap());

        storage.install(&plugin("Old", "old.crab")).await.unwrap();
        storage.install(&plugin("New", "new.crab")).await.unwrap();

        let animations = storage.fetch_all().await.unwrap();
        assert_eq!(animations.len(), 1);
        assert_eq!(animations[0].manifest.display_name, "New");
        assert_eq!(animations[0].path, PathBuf::from("new.crab"));
    }

    #[actix_web::test]
    async fn the_list_carries_the_tags_and_pointer_input() {
        let config = RustmasConfig {
            database_path: "sqlite::memory:".into(),
            controller: ControllerConfig {
                points_path: None,
                lights: Vec::new(),
                plugin_path: PathBuf::new(),
            },
            capture: CaptureConfig::default(),
            server: Default::default(),
            schedule: Default::default(),
        };
        let storage = Storage::new(SharedDbConnection::from_config(&config).await.unwrap());
        storage.install(&plugin("Draw", "draw.crab")).await.unwrap();

        let animations: Vec<_> = storage
            .fetch_all()
            .await
            .unwrap()
            .into_iter()
            .map(crate::animations::logic::to_animation)
            .collect();
        assert_eq!(animations.len(), 1);
        assert_eq!(animations[0].tags, vec!["3d", "rainbow"]);
        assert!(animations[0].pointer_input);
    }
}
