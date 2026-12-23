use std::collections::HashMap;

use log::warn;
use rustmas_animator::ControllerError;
use webapi_model::{Configuration, ConfigurationSchema, ParameterValue, ValueSchema};

use crate::db::SharedDbConnection;
use crate::parameters;
use crate::state::SharedState;

#[derive(Debug, thiserror::Error)]
pub enum LogicError {
    #[error("failed to perform operation: {0}")]
    InternalError(String),

    #[error("no animation selected")]
    NoAnimationSelected,

    #[error("another animation is playing: {}", .0.as_deref().unwrap_or("none"))]
    OtherAnimation(Option<String>),

    #[error("the lights are reserved")]
    LightsReserved,
}

impl From<ControllerError> for LogicError {
    fn from(error: ControllerError) -> Self {
        match error {
            ControllerError::LightsReserved => LogicError::LightsReserved,
            error => LogicError::InternalError(error.to_string()),
        }
    }
}

/// Fails if the request is for another animation than the one playing.
async fn ensure_playing(
    controller: &rustmas_animator::Controller,
    expected: Option<&str>,
) -> Result<(), LogicError> {
    let Some(expected) = expected else {
        return Ok(());
    };
    match controller.current_animation_id().await {
        Some(current) if current == expected => Ok(()),
        current => Err(LogicError::OtherAnimation(current)),
    }
}

pub struct Logic {
    storage: parameters::Storage,
    state: SharedState,
}

impl Logic {
    pub fn from(conn: SharedDbConnection, state: SharedState) -> Self {
        Self {
            storage: parameters::Storage::new(conn),
            state,
        }
    }

    /// The saved values of an animation, if there are any that can be read.
    pub async fn saved(&self, animation_id: &str) -> Option<HashMap<String, ParameterValue>> {
        self.storage
            .fetch(animation_id)
            .await
            .inspect_err(|e| warn!("Cannot read the saved parameters of {animation_id}: {e}"))
            .ok()
            .flatten()
    }

    /// Changes the parameters in `changes`; the others keep their values, as they may have been
    /// changed by another client. Returns the revision of the state with the changes.
    pub async fn set(
        &self,
        controller: &mut rustmas_animator::Controller,
        animation_id: Option<&str>,
        changes: HashMap<String, ParameterValue>,
    ) -> Result<u64, LogicError> {
        if controller.lights_reserved() {
            return Err(LogicError::LightsReserved);
        }
        ensure_playing(controller, animation_id).await?;
        let mut values = controller.get_parameter_values().await?;
        values.extend(changes);
        let configuration = controller.set_parameters(&values).await?;
        Ok(self.state.values_changed(configuration))
    }

    pub async fn restore_from_db(
        &self,
        controller: &mut rustmas_animator::Controller,
        configuration: Configuration,
    ) -> Result<Configuration, LogicError> {
        let db_params = self
            .storage
            .fetch(&configuration.id)
            .await
            .map_err(|e| LogicError::InternalError(e.to_string()))?;

        let Some(values) = db_params else {
            match controller.get_parameter_values().await {
                Ok(params) => {
                    let _ = self.storage.save(&configuration.id, &params).await;
                }
                Err(e) => {
                    warn!("Failed to set parameters in DB: {}", e);
                }
            }
            return Ok(configuration);
        };

        let defaults = controller
            .get_parameter_values()
            .await
            .map_err(|e| LogicError::InternalError(e.to_string()))?;

        let values = reconcile_parameters(defaults, values, &configuration.schema);
        let _ = controller.set_parameters(&values).await;
        Ok(Configuration {
            values,
            ..configuration
        })
    }

    pub async fn save(
        &self,
        controller: &rustmas_animator::Controller,
        animation_id: Option<&str>,
    ) -> Result<(), LogicError> {
        ensure_playing(controller, animation_id).await?;
        let parameter_values = controller
            .get_parameter_values()
            .await
            .map_err(|e| LogicError::InternalError(e.to_string()))?;

        let animation_id = controller
            .current_animation_id()
            .await
            .ok_or(LogicError::NoAnimationSelected)?;

        self.storage
            .save(&animation_id, &parameter_values)
            .await
            .map_err(|e| LogicError::InternalError(e.to_string()))?;
        self.state.values_saved();
        Ok(())
    }

    pub async fn reset(
        &self,
        controller: &mut rustmas_animator::Controller,
        animation_id: Option<&str>,
    ) -> Result<Configuration, LogicError> {
        if controller.lights_reserved() {
            return Err(LogicError::LightsReserved);
        }
        ensure_playing(controller, animation_id).await?;

        let animation_id = controller
            .current_animation_id()
            .await
            .ok_or(LogicError::NoAnimationSelected)?;

        let params = self
            .storage
            .fetch(&animation_id)
            .await
            .map_err(|e| LogicError::InternalError(e.to_string()))?
            .ok_or_else(|| {
                LogicError::InternalError("No parameters stored for this animation".to_string())
            })?;
        let configuration = controller.set_parameters(&params).await?;
        self.state.values_changed(configuration.clone());
        self.state.values_saved();
        Ok(configuration)
    }
}

/// The values which fit the schema; the defaults in place of the others.
pub(crate) fn reconcile_parameters(
    defaults: HashMap<String, ParameterValue>,
    mut values: HashMap<String, ParameterValue>,
    schema: &ConfigurationSchema,
) -> HashMap<String, ParameterValue> {
    let mut schema_map = schema
        .parameters
        .iter()
        .map(|s| (s.id.clone(), s.value.clone()))
        .collect::<HashMap<_, _>>();

    defaults
        .into_iter()
        .map(|(id, v)| {
            let new_value = if let (Some(param_value), Some(schema_value)) =
                (values.remove(&id), schema_map.remove(&id))
            {
                match (param_value, schema_value) {
                    (n @ ParameterValue::Number(_), ValueSchema::Speed) => n,
                    (n @ ParameterValue::Number(_), ValueSchema::Percentage) => n,
                    (ParameterValue::Number(n), ValueSchema::Number { min, max, step }) => {
                        ParameterValue::Number(
                            ((n.clamp(min, max) - min) / step).round() * step + min,
                        )
                    }
                    (c @ ParameterValue::Color(_), ValueSchema::Color) => c,
                    (ParameterValue::EnumOption(e), ValueSchema::Enum { values }) => {
                        if values.into_iter().any(|en| en.value == e) {
                            ParameterValue::EnumOption(e)
                        } else {
                            v
                        }
                    }
                    _ => v,
                }
            } else {
                v
            };
            (id, new_value)
        })
        .collect()
}
