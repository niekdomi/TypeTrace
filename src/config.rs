//! User configuration, loaded from TOML with defaults for every field.

use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Top-level configuration file contents.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub capture: CaptureConfig,
    pub privacy: PrivacyConfig,
    pub storage: StorageConfig,
}

/// Which keyboards to read and how to interpret their scancodes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CaptureConfig {
    pub devices: DeviceSelection,
    pub layout: Option<String>,
    pub variant: Option<String>,
    pub options: Option<String>,
}

/// Rules for which keystrokes are allowed to reach storage.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrivacyConfig {
    /// Modifiers a key press needs to be recorded; 0 records every key.
    pub min_modifiers: u8,
    pub ignored_apps: Vec<String>,
}

/// Database write behaviour.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StorageConfig {
    pub flush_interval_secs: u64,
    pub bucket_secs: i64,
}

/// Strategy for picking keyboards out of the ones the backend reports.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceSelection {
    /// Prefer virtual keyboards when a remapper created one, otherwise take every keyboard.
    #[default]
    Auto,
    /// Read every keyboard the backend reports.
    All,
    /// Read only devices whose name contains one of these substrings.
    Named(Vec<String>),
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            flush_interval_secs: 60,
            bucket_secs: 3600,
        }
    }
}

impl Config {
    /// Loads configuration from `path`, returning defaults when the file is absent.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text)
                .with_context(|| format!("parsing config file {}", path.display())),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err).with_context(|| format!("reading config file {}", path.display())),
        }
    }

    /// Writes the configuration to `path`, creating parent directories as needed.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = toml::to_string_pretty(self)?;
        std::fs::write(path, text)
            .with_context(|| format!("writing config file {}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip_through_toml() {
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(parsed.privacy.min_modifiers, 0);
        assert_eq!(parsed.capture.devices, DeviceSelection::Auto);
    }

    #[test]
    fn partial_config_keeps_defaults() {
        let parsed: Config = toml::from_str("[privacy]\nmin_modifiers = 1\n").unwrap();
        assert_eq!(parsed.privacy.min_modifiers, 1);
        assert_eq!(parsed.storage.bucket_secs, 3600);
    }
}
