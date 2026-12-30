use std::collections::HashMap;

pub mod capture;
pub mod playlists;
pub mod schedule;
pub mod state;

pub use animation_api::event::Event;
pub use animation_api::schema::{
    Configuration, ConfigurationSchema, ParameterSchema, ParameterValue, ValueSchema,
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(untagged)]
pub enum ApiResponse<T> {
    Error { error: String },
    Success(T),
}

impl<T> From<ApiResponse<T>> for Result<T, String> {
    fn from(val: ApiResponse<T>) -> Self {
        match val {
            ApiResponse::Success(t) => Ok(t),
            ApiResponse::Error { error } => Err(error),
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Parameter {
    schema: ParameterSchema,
    value: ParameterValue,
}

#[derive(Serialize, Deserialize)]
pub struct SwitchAnimationRequest {
    pub animation_id: String,
    pub params: Option<HashMap<String, ParameterValue>>,
}

#[derive(Serialize, Deserialize)]
pub struct RemoveAnimationRequest {
    pub animation_id: String,
}

#[derive(Serialize, Deserialize)]
pub struct SwitchAnimationResponse {
    pub animation: Configuration,
}

#[derive(Serialize, Deserialize)]
pub struct GetEventGeneratorSchemaResponse {
    pub event_generators: Vec<Configuration>,
}

#[derive(Serialize, Deserialize)]
pub struct SetEventGeneratorParametersRequest {
    pub event_generators: HashMap<String, HashMap<String, ParameterValue>>,
}

#[derive(Serialize, Deserialize)]
pub struct SendEventRequest {
    pub event: Event,
}

#[derive(Serialize, Deserialize)]
pub struct GetParametersResponse {
    pub animation: Option<Configuration>,
}

#[derive(Serialize, Deserialize)]
pub struct SetAnimationParametersRequest {
    /// The animation the values are for. If another one plays by now, the request is refused
    /// with 412.
    #[serde(default)]
    pub animation_id: Option<String>,
    /// The entry of the playlist which the values are for. As the next one may play the same
    /// animation, this tells them apart. If another one, or none, plays by now, the request is
    /// refused with 412.
    #[serde(default)]
    pub entry_id: Option<u64>,
    /// The parameters missing here keep their values.
    pub values: HashMap<String, ParameterValue>,
}

/// The optional body of requests to save or reset the parameters.
#[derive(Serialize, Deserialize)]
pub struct PlayingAnimationRequest {
    /// If another animation plays by now, the request is refused with 412.
    pub animation_id: String,
    /// As in [`SetAnimationParametersRequest`].
    #[serde(default)]
    pub entry_id: Option<u64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Animation {
    pub id: String,
    pub name: String,
    /// The tags of the plugin's manifest (`3d`, `rainbow`, `testing`, ...).
    #[serde(default)]
    pub tags: Vec<String>,
    /// The animation reacts to pointer events; see `PluginManifest::pointer_input`.
    #[serde(default)]
    pub pointer_input: bool,
}

#[derive(Serialize, Deserialize)]
pub struct ListAnimationsResponse {
    pub animations: Vec<Animation>,
    pub current_animation_id: Option<String>,
}

/// Asks for the translations of the animations into a language (BCP 47).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AnimationTranslationsQuery {
    pub language: String,
}

/// The translations of an animation into the language closest to the one asked for: Fluent
/// source, with the messages named in `rustmas_i18n::plugin`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AnimationTranslation {
    pub language: String,
    pub source: String,
}

/// By animation ID; animations without translations into the language are left out.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct AnimationTranslationsResponse {
    pub animations: HashMap<String, AnimationTranslation>,
}

#[derive(Serialize, Deserialize)]
pub struct GetPointsResponse {
    pub points: Vec<(f32, f32, f32)>,
}
