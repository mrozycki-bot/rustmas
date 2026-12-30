mod config;
mod controller;
mod factory;
mod reservation;

/// What [`AnimationFactory`] makes and [`Controller`] plays.
pub use animation_wasm_bindings::host::{AnimationPlugin, AnimationPluginError, PluginFailure};
pub use config::ControllerConfig;
pub use controller::{Controller, ControllerError, EventGenerators, StoppedAnimation};
pub use factory::{AnimationFactory, AnimationFactoryError, points_from_path};
pub use reservation::{DEFAULT_CONFIRMATION_TIMEOUT, LightsReservation, ShowError};
/// The light clients which a [`Controller`] sends frames to.
pub use rustmas_light_client as light_client;
