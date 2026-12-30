use std::{num::NonZeroU64, path::PathBuf};

use chrono_tz::Tz;
use log::{info, warn};
use rustmas_animator::ControllerConfig;
use serde::{Deserialize, Deserializer};

#[derive(Debug, Clone, Deserialize)]
pub struct RustmasConfig {
    pub database_path: PathBuf,
    pub controller: ControllerConfig,
    #[serde(default, deserialize_with = "default_if_empty")]
    pub capture: CaptureConfig,
    #[serde(default, deserialize_with = "default_if_empty")]
    pub server: ServerConfig,
    #[serde(default, deserialize_with = "default_if_empty")]
    pub schedule: ScheduleConfig,
}

/// Accepts a section without any settings, like one whose lines are all commented out.
fn default_if_empty<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

/// Where the web API listens.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    /// Address to listen on, such as `127.0.0.1` to accept local connections only.
    pub address: String,
    pub port: u16,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            address: "0.0.0.0".into(),
            port: 8081,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ScheduleConfig {
    /// The time zone of the times in the schedule, such as `Europe/Warsaw`. The one of the computer if
    /// there is none.
    pub time_zone: Option<String>,
}

impl ScheduleConfig {
    pub fn zone(&self) -> anyhow::Result<Tz> {
        if let Some(name) = &self.time_zone {
            return name.parse().map_err(|_| {
                anyhow::anyhow!(
                    "unknown time zone {name:?} in schedule.time_zone of the configuration: it has \
                     to be a name such as \"Europe/Warsaw\" or \"UTC\""
                )
            });
        }
        let zone = iana_time_zone::get_timezone()
            .ok()
            .and_then(|name| name.parse().ok());
        Ok(match zone {
            Some(zone) => {
                info!("The schedule uses the time zone of the computer, {zone}");
                zone
            }
            None => {
                warn!(
                    "Cannot find out the time zone of the computer, so the schedule uses UTC. Set \
                     schedule.time_zone in the configuration"
                );
                Tz::UTC
            }
        })
    }
}

/// Capturing light positions.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct CaptureConfig {
    /// Directory for capture sessions.
    pub path: PathBuf,
    /// How long after its last request an active session gives the lights back.
    pub idle_timeout_seconds: NonZeroU64,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            path: "captures".into(),
            idle_timeout_seconds: NonZeroU64::new(600).expect("not zero"),
        }
    }
}

#[cfg(test)]
mod tests {
    use ::config::{Config, File, FileFormat};

    use super::*;

    fn parse(section: &str) -> Result<RustmasConfig, ::config::ConfigError> {
        let yaml = format!(
            "database_path: db.sqlite\n\
             controller:\n  plugin_path: plugins\n  lights: []\n\
             {section}"
        );
        Config::builder()
            .add_source(File::from_str(&yaml, FileFormat::Yaml))
            .build()?
            .try_deserialize()
    }

    #[test]
    fn the_capture_section_is_optional() {
        for yaml in ["", "capture: {}\n", "capture:\n"] {
            let config = parse(yaml).unwrap();

            assert_eq!(config.capture.path, PathBuf::from("captures"));
            assert_eq!(config.capture.idle_timeout_seconds.get(), 600);
        }
    }

    #[test]
    fn capture_settings_can_be_set_one_by_one() {
        let config = parse("capture:\n  idle_timeout_seconds: 5\n").unwrap();
        assert_eq!(config.capture.path, PathBuf::from("captures"));
        assert_eq!(config.capture.idle_timeout_seconds.get(), 5);

        let config = parse("capture:\n  path: /var/captures\n").unwrap();
        assert_eq!(config.capture.path, PathBuf::from("/var/captures"));
        assert_eq!(config.capture.idle_timeout_seconds.get(), 600);
    }

    #[test]
    fn the_server_section_is_optional() {
        for yaml in ["", "server: {}\n", "server:\n"] {
            let config = parse(yaml).unwrap();

            assert_eq!(config.server.address, "0.0.0.0");
            assert_eq!(config.server.port, 8081);
        }
    }

    #[test]
    fn the_time_zone_is_optional_and_has_to_be_known() {
        for yaml in ["", "schedule:\n"] {
            assert_eq!(parse(yaml).unwrap().schedule.time_zone, None);
        }

        let config = parse("schedule:\n  time_zone: Europe/Warsaw\n").unwrap();
        assert_eq!(config.schedule.zone().unwrap(), Tz::Europe__Warsaw);

        let config = parse("schedule:\n  time_zone: Warsaw\n").unwrap();
        let error = config.schedule.zone().unwrap_err().to_string();
        assert!(error.contains("\"Warsaw\""), "{error}");
    }

    #[test]
    fn server_settings_can_be_set_one_by_one() {
        let config = parse("server:\n  address: 127.0.0.1\n").unwrap();
        assert_eq!(config.server.address, "127.0.0.1");
        assert_eq!(config.server.port, 8081);

        let config = parse("server:\n  port: 54035\n").unwrap();
        assert_eq!(config.server.address, "0.0.0.0");
        assert_eq!(config.server.port, 54035);
    }

    #[test]
    fn an_idle_timeout_of_zero_is_an_error() {
        assert!(parse("capture:\n  idle_timeout_seconds: 0\n").is_err());
    }

    #[test]
    fn the_example_configuration_is_valid() {
        let config: RustmasConfig = Config::builder()
            .add_source(File::from_str(
                include_str!("../../Rustmas.example.yaml"),
                FileFormat::Yaml,
            ))
            .build()
            .unwrap()
            .try_deserialize()
            .unwrap();

        assert_eq!(config.capture.path, PathBuf::from("captures"));
        assert_eq!(config.capture.idle_timeout_seconds.get(), 600);
    }
}
