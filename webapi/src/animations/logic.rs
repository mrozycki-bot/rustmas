use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use log::warn;
use rustmas_animator::{
    AnimationFactory, AnimationFactoryError, AnimationPlugin, ControllerError, PluginFailure,
};
use webapi_model::{
    Animation, AnimationTranslation, AnimationTranslationsResponse, Configuration,
    ListAnimationsResponse, ParameterValue, capture::AnimationReload, playlists::PlaylistEntry,
};

use crate::animations;
use crate::config::RustmasConfig;
use crate::db::SharedDbConnection;
use crate::parameters::{self, reconcile_parameters};
use crate::program::PlaylistState;
use crate::state::SharedState;

/// The animation as the API lists it.
pub(crate) fn to_animation(db_plugin: animations::storage::DbAnimation) -> Animation {
    Animation {
        id: db_plugin.animation_id,
        name: db_plugin.manifest.display_name,
        tags: db_plugin.manifest.tags,
        pointer_input: db_plugin.manifest.pointer_input,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LogicError {
    #[error("failed to perform operation: {0}")]
    InternalError(String),

    #[error("no such animation: {0}")]
    NoSuchAnimation(String),

    #[error("selected animation plugin exists, but is not valid: {0}")]
    InvalidAnimation(#[from] AnimationFactoryError),

    #[error("no animation selected")]
    NoAnimationSelected,

    #[error("the lights are reserved")]
    LightsReserved,
}

impl From<ControllerError> for LogicError {
    fn from(error: ControllerError) -> Self {
        match error {
            ControllerError::LightsReserved => LogicError::LightsReserved,
            ControllerError::AnimationPluginError(e) => LogicError::InvalidAnimation(e.into()),
            error => LogicError::InternalError(error.to_string()),
        }
    }
}

impl LogicError {
    /// What the animation did wrong, if it is to blame.
    fn failure(&self) -> Option<PluginFailure> {
        match self {
            LogicError::InvalidAnimation(AnimationFactoryError::AnimationError(e)) => e.failure(),
            _ => None,
        }
    }
}

/// Fails early while the lights are reserved, so that the answer doesn't depend on whether the
/// animation can be found and loaded. The controller checks again when changing the animation.
fn ensure_lights_free(controller: &rustmas_animator::Controller) -> Result<(), LogicError> {
    if controller.lights_reserved() {
        Err(LogicError::LightsReserved)
    } else {
        Ok(())
    }
}

/// An animation which is ready to be started with its values.
pub struct Prepared {
    plugin: AnimationPlugin,
    /// As far as they fit its schema.
    values: HashMap<String, ParameterValue>,
    /// The positions of the lights when it was loaded.
    points: Arc<[(f64, f64, f64)]>,
}

pub struct Logic {
    storage: animations::Storage,
    animation_factory: AnimationFactory,
    state: SharedState,
}

impl Logic {
    pub fn from(
        conn: SharedDbConnection,
        config: &RustmasConfig,
        state: SharedState,
        points: Vec<(f64, f64, f64)>,
    ) -> Self {
        Self {
            storage: animations::Storage::new(conn),
            animation_factory: AnimationFactory::new(&config.controller, points),
            state,
        }
    }

    pub async fn reload(
        &self,
        controller: &mut rustmas_animator::Controller,
        parameters: &parameters::Logic,
    ) -> Result<Configuration, LogicError> {
        ensure_lights_free(controller)?;
        let animation_id = controller
            .current_animation_id()
            .await
            .ok_or(LogicError::NoAnimationSelected)?;

        self.switch(&animation_id, None, controller, parameters)
            .await
    }

    /// As [`Self::reload`], for an entry of a playlist, which gets back the values it has there.
    pub async fn reload_entry(
        &self,
        entry: PlaylistEntry,
        playlist: PlaylistState,
        controller: &rustmas_animator::Controller,
    ) -> Result<Configuration, LogicError> {
        ensure_lights_free(controller)?;
        let prepared = self.prepare(&entry.animation_id, entry.values).await?;
        self.start(prepared, controller, Some(playlist)).await
    }

    /// Starts an animation. If that fails, what played before goes on.
    pub async fn switch(
        &self,
        animation_id: &str,
        initial_parameters: Option<HashMap<String, ParameterValue>>,
        controller: &mut rustmas_animator::Controller,
        parameters: &parameters::Logic,
    ) -> Result<Configuration, LogicError> {
        ensure_lights_free(controller)?;
        let mut plugin = self.load(animation_id).await?;
        let (values, saved) = match initial_parameters {
            Some(values) => {
                let saved = parameters.saved(animation_id).await.unwrap_or_default();
                (Some(values), Some(saved))
            }
            None => {
                let configuration = plugin
                    .configuration()
                    .await
                    .map_err(AnimationFactoryError::from)?;
                (parameters.restored(&configuration).await, None)
            }
        };
        // Before switching, so that it never renders with other values.
        if let Some(values) = &values {
            plugin
                .set_parameters(values)
                .await
                .map_err(AnimationFactoryError::from)?;
        }
        let configuration = controller.switch_animation(plugin).await?;
        self.state.animation_started(controller, saved, None).await;
        Ok(Configuration {
            values: values.unwrap_or(configuration.values),
            ..configuration
        })
    }

    /// Loads an animation for a playlist or the schedule, with the values given as far as they fit its
    /// schema, without starting it. May take a while, so the controller shouldn't be locked.
    pub async fn prepare(
        &self,
        animation_id: &str,
        values: HashMap<String, ParameterValue>,
    ) -> Result<Prepared, LogicError> {
        // Before loading: at worst they are taken for old ones.
        let points = self.animation_factory.points();
        let mut plugin = self.load(animation_id).await?;
        let configuration = plugin
            .configuration()
            .await
            .map_err(AnimationFactoryError::from)?;
        let values = reconcile_parameters(configuration.values, values, &configuration.schema);
        plugin
            .set_parameters(&values)
            .await
            .map_err(AnimationFactoryError::from)?;
        Ok(Prepared {
            plugin,
            values,
            points,
        })
    }

    /// Whether the animation knows where the lights are now.
    pub fn is_current(&self, prepared: &Prepared) -> bool {
        Arc::ptr_eq(&prepared.points, &self.animation_factory.points())
    }

    /// Starts an animation, as an entry of a playlist if there is one. If that fails, what played
    /// before goes on.
    pub async fn start(
        &self,
        prepared: Prepared,
        controller: &rustmas_animator::Controller,
        playlist: Option<PlaylistState>,
    ) -> Result<Configuration, LogicError> {
        let configuration = controller.switch_animation(prepared.plugin).await?;
        self.state
            .animation_started(controller, Some(prepared.values), playlist)
            .await;
        Ok(configuration)
    }

    async fn load(&self, animation_id: &str) -> Result<AnimationPlugin, LogicError> {
        let db_plugin = self
            .storage
            .fetch_by_id(animation_id)
            .await
            .map_err(|e| LogicError::InternalError(e.to_string()))?
            .ok_or_else(|| LogicError::NoSuchAnimation(animation_id.to_owned()))?;
        Ok(self
            .animation_factory
            .make_from_path(&db_plugin.path)
            .await?)
    }

    /// The values a new entry of a playlist gets: the given ones, otherwise the saved ones of the
    /// animation, otherwise its defaults, which it has to be loaded for.
    pub async fn values_for_entry(
        &self,
        animation_id: &str,
        given: Option<HashMap<String, ParameterValue>>,
        parameters: &parameters::Logic,
    ) -> Result<HashMap<String, ParameterValue>, LogicError> {
        self.storage
            .fetch_by_id(animation_id)
            .await
            .map_err(|e| LogicError::InternalError(e.to_string()))?
            .ok_or_else(|| LogicError::NoSuchAnimation(animation_id.to_owned()))?;
        if let Some(values) = given {
            return Ok(values);
        }
        if let Some(saved) = parameters.saved(animation_id).await {
            return Ok(saved);
        }
        let configuration = self
            .load(animation_id)
            .await?
            .configuration()
            .await
            .map_err(AnimationFactoryError::from)?;
        Ok(configuration.values)
    }

    /// Starts the animation which played before a restart with the values it had, as far as they
    /// fit its schema, which may have changed since. They may differ from the saved ones.
    ///
    /// Returns `false` if the animation did something wrong. This is published, and it shouldn't be
    /// started by itself again.
    pub async fn resume(
        &self,
        animation_id: &str,
        values: HashMap<String, ParameterValue>,
        controller: &rustmas_animator::Controller,
        parameters: &parameters::Logic,
        entry: Option<(PlaylistState, PlaylistEntry)>,
    ) -> Result<bool, LogicError> {
        let result = self
            .try_resume(animation_id, values, controller, parameters, entry)
            .await;
        let Err(error) = result else {
            return Ok(true);
        };
        let Some(failure) = error.failure() else {
            return Err(error);
        };
        warn!("Animation {animation_id} failed to continue: {error}");
        self.state
            .animation_stopped(super::failures::stopped(animation_id.to_owned(), failure));
        Ok(false)
    }

    async fn try_resume(
        &self,
        animation_id: &str,
        values: HashMap<String, ParameterValue>,
        controller: &rustmas_animator::Controller,
        parameters: &parameters::Logic,
        entry: Option<(PlaylistState, PlaylistEntry)>,
    ) -> Result<(), LogicError> {
        let mut plugin = self.load(animation_id).await?;
        let Configuration {
            schema,
            values: defaults,
            ..
        } = plugin
            .configuration()
            .await
            .map_err(AnimationFactoryError::from)?;
        let (playlist, entry) = entry.unzip();
        let saved = match entry {
            Some(entry) => Some(entry.values),
            None => parameters.saved(animation_id).await,
        };
        let saved = saved
            .filter(|saved| *saved != values)
            .map(|saved| reconcile_parameters(defaults.clone(), saved, &schema));

        // Before switching, so that it never renders with other values.
        plugin
            .set_parameters(&reconcile_parameters(defaults, values, &schema))
            .await
            .map_err(AnimationFactoryError::from)?;
        controller.switch_animation(plugin).await?;
        self.state
            .animation_started(controller, saved, playlist)
            .await;
        Ok(())
    }

    pub async fn turn_off(
        &self,
        controller: &rustmas_animator::Controller,
    ) -> Result<(), LogicError> {
        controller.turn_off().await?;
        self.state.animation_started(controller, None, None).await;
        Ok(())
    }

    /// Replaces the points which animations are created with from now on.
    pub fn set_points(&self, points: Vec<(f64, f64, f64)>) {
        self.animation_factory.set_points(points);
    }

    /// Creates the running animation anew, so that it gets the current points, and gives it the
    /// parameter values it has now, whether saved or not. If that isn't possible, the animation is
    /// turned off, as it would keep using the old points.
    pub async fn recreate(&self, controller: &mut rustmas_animator::Controller) -> AnimationReload {
        let Some(animation_id) = controller.current_animation_id().await else {
            return AnimationReload::NoAnimation;
        };
        let reload = match self.try_recreate(&animation_id, controller).await {
            Ok(()) => AnimationReload::Reloaded { animation_id },
            Err(reason) => {
                warn!("Failed to reload animation {animation_id}, turning it off: {reason}");
                if let Err(e) = controller.turn_off().await {
                    warn!("Failed to turn off animation {animation_id}: {e}");
                }
                AnimationReload::TurnedOff {
                    animation_id,
                    reason,
                }
            }
        };
        self.state.animation_recreated(controller).await;
        reload
    }

    async fn try_recreate(
        &self,
        animation_id: &str,
        controller: &mut rustmas_animator::Controller,
    ) -> Result<(), String> {
        let values = controller
            .get_parameter_values()
            .await
            .map_err(|e| format!("cannot read its parameters: {e}"))?;
        let db_plugin = self
            .storage
            .fetch_by_id(animation_id)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("it is not on the list of animations anymore")?;
        let mut plugin = self
            .animation_factory
            .make_from_path(&db_plugin.path)
            .await
            .map_err(|e| e.to_string())?;
        // Before switching, so that it never renders with other values.
        plugin
            .set_parameters(&values)
            .await
            .map_err(|e| format!("cannot set its parameters: {e}"))?;
        controller
            .switch_animation(plugin)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn discover(
        &self,
        controller: &rustmas_animator::Controller,
    ) -> Result<ListAnimationsResponse, LogicError> {
        let animations = self
            .animation_factory
            .discover()
            .map_err(|e| LogicError::InternalError(e.to_string()))?;

        for (id, config) in animations.iter() {
            let _ = self.storage.install(config).await.inspect_err(|e| {
                warn!(
                    "Failed to install animation plugin with ID {id}, from path {:?}: {e}",
                    config.path
                )
            });
        }

        self.list_changed(controller).await
    }

    pub async fn install(
        &self,
        controller: &rustmas_animator::Controller,
        path: &Path,
    ) -> Result<ListAnimationsResponse, LogicError> {
        let plugin_config = self.animation_factory.install(path).await?;
        self.storage
            .install(&plugin_config)
            .await
            .map_err(|e| LogicError::InternalError(e.to_string()))?;
        self.list_changed(controller).await
    }

    pub async fn remove(
        &self,
        controller: &rustmas_animator::Controller,
        animation_id: &str,
    ) -> Result<ListAnimationsResponse, LogicError> {
        let path = self
            .storage
            .delete(animation_id)
            .await
            .map_err(|e| LogicError::InternalError(e.to_string()))?;

        // Published even if the file can't be removed, as the animation isn't registered anymore.
        let list = self.list_changed(controller).await;
        tokio::fs::remove_file(path)
            .await
            .map_err(|e| LogicError::InternalError(e.to_string()))?;
        list
    }

    /// Lists the animations and publishes the list.
    pub async fn list_changed(
        &self,
        controller: &rustmas_animator::Controller,
    ) -> Result<ListAnimationsResponse, LogicError> {
        let list = self.list(controller).await?;
        self.state.animations_changed(list.animations.clone());
        Ok(list)
    }

    pub async fn list(
        &self,
        controller: &rustmas_animator::Controller,
    ) -> Result<ListAnimationsResponse, LogicError> {
        Ok(ListAnimationsResponse {
            animations: self
                .storage
                .fetch_all()
                .await
                .map_err(|e| LogicError::InternalError(e.to_string()))?
                .into_iter()
                .map(to_animation)
                .collect(),
            current_animation_id: controller.current_animation_id().await,
        })
    }

    /// The translations of the registered animations into the language closest to `language`,
    /// read from their CRAB files. A file that cannot be read is left out.
    pub async fn translations(
        &self,
        language: &str,
    ) -> Result<AnimationTranslationsResponse, LogicError> {
        let plugins: Vec<_> = self
            .storage
            .fetch_all()
            .await
            .map_err(|e| LogicError::InternalError(e.to_string()))?
            .into_iter()
            .map(|p| (p.animation_id, p.path))
            .collect();
        let language = language.to_owned();
        let animations = tokio::task::spawn_blocking(move || {
            plugins
                .into_iter()
                .filter_map(|(id, path)| {
                    let mut translations = animation_wrapper::unwrap::translations_from_crab(&path)
                        .inspect_err(|e| warn!("Cannot read the translations in {path:?}: {e}"))
                        .ok()?;
                    let available: Vec<String> = translations.keys().cloned().collect();
                    let best = rustmas_i18n::best_match([&language], &available)?;
                    let source = translations.remove(best)?;
                    Some((
                        id,
                        AnimationTranslation {
                            language: best.to_owned(),
                            source,
                        },
                    ))
                })
                .collect()
        })
        .await
        .map_err(|e| LogicError::InternalError(e.to_string()))?;
        Ok(AnimationTranslationsResponse { animations })
    }
}
