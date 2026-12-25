use std::path::PathBuf;

use rustmas_light_client::LightsConfig;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControllerConfig {
    /// The points file of earlier versions, which is imported once. Unused otherwise.
    #[serde(default)]
    pub points_path: Option<PathBuf>,
    pub lights: Vec<LightsConfig>,
    pub plugin_path: PathBuf,
}
