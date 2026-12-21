use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PluginApiVersion {
    #[serde(rename = "0.9")]
    V0_9,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub display_name: String,
    pub author: String,
    pub api_version: PluginApiVersion,
    pub version: String,
    pub tags: Vec<String>,
    /// The animation reacts to pointer events (`MouseDown`, `MouseMove`, `MouseUp`): the WebUI
    /// starts it with dragging on the tree painting instead of orbiting the camera.
    #[serde(default)]
    pub pointer_input: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginConfig {
    pub manifest: PluginManifest,
    pub path: PathBuf,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_without_pointer_input_does_not_take_it() {
        let manifest: PluginManifest = serde_json::from_str(
            r#"{"id": "a", "display_name": "A", "author": "x", "api_version": "0.9",
                "version": "1.0", "tags": ["3d"]}"#,
        )
        .unwrap();
        assert!(!manifest.pointer_input);
    }

    #[test]
    fn a_manifest_can_declare_pointer_input() {
        let manifest: PluginManifest = serde_json::from_str(
            r#"{"id": "a", "display_name": "A", "author": "x", "api_version": "0.9",
                "version": "1.0", "tags": [], "pointer_input": true}"#,
        )
        .unwrap();
        assert!(manifest.pointer_input);
    }
}
