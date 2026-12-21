use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
    time::SystemTime,
};

use animation_api::plugin_config::PluginConfig;
use animation_wasm_bindings::host::{AnimationPlugin, AnimationPluginError};
use animation_wrapper::{PluginConfigError, unwrap};
use itertools::Itertools;
use log::info;

use crate::ControllerConfig;

#[derive(Debug, thiserror::Error)]
pub enum AnimationFactoryError {
    #[error("internal error: {reason}")]
    InternalError { reason: String },

    #[error("animation not found")]
    AnimationNotFound,

    #[error("problem with plugin configuration: {0}")]
    InvalidPlugin(#[from] PluginConfigError),

    #[error(
        "invalid plugin ID {0:?}: only ASCII letters, digits, '.', '_' and '-' are allowed, \
         and it cannot start with '.'"
    )]
    InvalidPluginId(String),

    #[error("animation failed to start: {0}")]
    AnimationFailedToStart(#[from] std::io::Error),

    #[error(transparent)]
    AnimationError(#[from] AnimationPluginError),

    #[error("invalid points file: {0}")]
    InvalidPointsFile(#[from] csv::Error),
}

pub struct AnimationFactory {
    plugin_dir: PathBuf,
    points: RwLock<Points>,
}

/// Positions of the lights, which new plugins are created with.
type Points = Arc<[(f64, f64, f64)]>;

pub fn points_from_path(path: &Path) -> Result<Vec<(f64, f64, f64)>, AnimationFactoryError> {
    let points: Vec<_> = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_path(path)?
        .deserialize()
        .try_collect()?;

    info!(
        "Loaded {} points from {}",
        points.len(),
        path.to_string_lossy()
    );
    Ok(points)
}

fn modified_at(path: &Path) -> SystemTime {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Plugin IDs come from uploaded manifests and are used as file names, so they
/// must not be able to point outside of the plugin directory.
fn is_valid_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

impl AnimationFactory {
    pub fn from_config(config: &ControllerConfig) -> Result<Self, AnimationFactoryError> {
        Ok(Self {
            plugin_dir: config.plugin_path.clone(),
            points: RwLock::new(points_from_path(&config.points_path)?.into()),
        })
    }

    /// Finds the plugins in the plugin directory. If several files contain a
    /// plugin with the same ID, the most recently modified one is returned.
    pub fn discover(&self) -> Result<HashMap<String, PluginConfig>, AnimationFactoryError> {
        let mut plugins: Vec<_> = self
            .plugin_dir
            .read_dir()
            .map_err(|e| AnimationFactoryError::InternalError {
                reason: format!("Failed to read plugin directory: {e}"),
            })?
            .filter_map(|d| d.ok())
            .filter(|d| d.file_name().to_str().is_some_and(|d| d.ends_with(".crab")))
            .filter_map(|d| Some(d.path().to_owned()).zip(unwrap::unwrap_plugin(d.path()).ok()))
            .map(|(path, manifest)| (modified_at(&path), PluginConfig { manifest, path }))
            .collect();

        // Later entries replace earlier ones with the same ID.
        plugins.sort_by(|(a_time, a), (b_time, b)| (a_time, &a.path).cmp(&(b_time, &b.path)));

        Ok(plugins
            .into_iter()
            .map(|(_, config)| (config.manifest.id.clone(), config))
            .collect())
    }

    pub async fn make_from_path(
        &self,
        path: &Path,
    ) -> Result<AnimationPlugin, AnimationFactoryError> {
        Ok(AnimationPlugin::new(path, self.points().to_vec()).await?)
    }

    pub async fn install(&self, path: &Path) -> Result<PluginConfig, AnimationFactoryError> {
        let manifest = unwrap::unwrap_plugin(path)
            .map_err(|e| AnimationFactoryError::InvalidPlugin(PluginConfigError::InvalidCrab(e)))?;

        if !is_valid_plugin_id(&manifest.id) {
            return Err(AnimationFactoryError::InvalidPluginId(manifest.id));
        }

        let new_path = self.plugin_dir.join(format!("{}.crab", manifest.id));
        // The source can be on a different filesystem, where it can't be renamed
        // from. Copy it next to the destination first, so that the final rename
        // replaces any previous version atomically.
        let staging_path = self
            .plugin_dir
            .join(format!("{}.crab.partial", manifest.id));
        let result = match tokio::fs::copy(path, &staging_path).await {
            Ok(_) => tokio::fs::rename(&staging_path, &new_path).await,
            Err(e) => Err(e),
        };
        if let Err(e) = result {
            let _ = tokio::fs::remove_file(&staging_path).await;
            return Err(e.into());
        }

        Ok(PluginConfig {
            manifest,
            path: new_path,
        })
    }

    pub fn points(&self) -> Arc<[(f64, f64, f64)]> {
        // The lock only guards replacing the pointer, so it can't be left inconsistent.
        self.points
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Replaces the points. Plugins created from now on get the new ones; existing plugins keep
    /// theirs.
    pub fn set_points(&self, points: Vec<(f64, f64, f64)>) {
        *self
            .points
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = points.into();
    }
}

#[cfg(test)]
mod tests {
    use std::{fs::File, time::Duration};

    use animation_wrapper::wrap;

    use super::*;

    /// A fresh directory which is removed when dropped.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("rustmas-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write_plugin(path: &Path, id: &str, display_name: &str) {
        let manifest = path.with_extension("json");
        let wasm = path.with_extension("wasm");
        std::fs::write(
            &manifest,
            format!(
                r#"{{"id":"{id}","display_name":"{display_name}","author":"test",
                    "api_version":"0.9","version":"1.0","tags":[]}}"#
            ),
        )
        .unwrap();
        std::fs::write(&wasm, "not really wasm").unwrap();
        wrap::wrap_plugin(path, &wasm, &manifest, None).unwrap();
    }

    fn set_age(path: &Path, age: Duration) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - age)
            .unwrap();
    }

    #[tokio::test]
    async fn installs_a_copy_of_the_plugin() {
        let source = TestDir::new("install-source");
        let plugins = TestDir::new("install-plugins");
        let factory = AnimationFactory {
            plugin_dir: plugins.0.clone(),
            points: RwLock::new(Arc::new([])),
        };
        let upload = source.0.join("upload.crab");
        write_plugin(&upload, "io.test.plugin", "Plugin");

        let installed = factory.install(&upload).await.unwrap();

        assert_eq!(installed.path, plugins.0.join("io.test.plugin.crab"));
        assert_eq!(
            std::fs::read(&installed.path).unwrap(),
            std::fs::read(&upload).unwrap()
        );
        assert_eq!(std::fs::read_dir(&plugins.0).unwrap().count(), 1);
    }

    #[test]
    fn discovers_newest_of_plugins_sharing_an_id() {
        let dir = TestDir::new("discover");
        let factory = AnimationFactory {
            plugin_dir: dir.0.clone(),
            points: RwLock::new(Arc::new([])),
        };

        // Try both file name orders, so that the result can't depend on them.
        for (newer, older) in [("a.crab", "b.crab"), ("b.crab", "a.crab")] {
            write_plugin(&dir.0.join(newer), "io.test.plugin", "Newer");
            write_plugin(&dir.0.join(older), "io.test.plugin", "Older");
            set_age(&dir.0.join(older), Duration::from_secs(60));

            let plugins = factory.discover().unwrap();

            assert_eq!(plugins.len(), 1);
            assert_eq!(plugins["io.test.plugin"].path, dir.0.join(newer));
        }
    }

    #[test]
    fn points_are_replaced_through_a_shared_reference() {
        let dir = TestDir::new("points");
        let points_path = dir.0.join("lights.csv");
        std::fs::write(&points_path, "1,2,3\n4,5,6\n").unwrap();
        let factory = AnimationFactory::from_config(&ControllerConfig {
            points_path,
            lights: Vec::new(),
            plugin_path: dir.0.clone(),
        })
        .unwrap();
        let shared = &factory;
        let before = shared.points();
        assert_eq!(*before, [(1.0, 2.0, 3.0), (4.0, 5.0, 6.0)]);

        shared.set_points(vec![(7.0, 8.0, 9.0)]);

        assert_eq!(*shared.points(), [(7.0, 8.0, 9.0)]);
        // Whoever already has the old points keeps them unchanged.
        assert_eq!(before.len(), 2);
    }

    #[test]
    fn accepts_reverse_domain_plugin_ids() {
        for id in [
            "io.rustmas.classic",
            "io.rustmas.test.manual_sweep",
            "a-B_9",
        ] {
            assert!(is_valid_plugin_id(id), "{id:?} should be valid");
        }
    }

    #[test]
    fn rejects_plugin_ids_unsafe_as_file_names() {
        for id in [
            "",
            ".",
            "..",
            ".hidden",
            "../escaped",
            "nested/plugin",
            "/absolute/path",
            "back\\slash",
            "nul\0byte",
        ] {
            assert!(!is_valid_plugin_id(id), "{id:?} should be invalid");
        }
    }
}
