use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::model::Modifiers;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub capture: CaptureConfig,
    pub privacy: PrivacyConfig,
    pub storage: StorageConfig,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CaptureConfig {
    pub devices: DeviceSelection,
    pub layout: Option<String>,
    pub variant: Option<String>,
    pub options: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrivacyConfig {
    pub min_modifiers: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StorageConfig {
    pub flush_interval_secs: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceSelection {
    #[default]
    Auto,
    All,
    Named(Vec<String>),
}

impl PrivacyConfig {
    /// Decides whether a key press may be recorded.
    ///
    /// # Arguments
    /// * `modifiers` - Modifiers held during the press.
    ///
    /// # Returns
    /// `true` when at least `min_modifiers` were held.
    pub const fn allows(&self, modifiers: Modifiers) -> bool {
        modifiers.bits().count_ones() >= self.min_modifiers as u32
    }
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            flush_interval_secs: 60,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text)
                .with_context(|| format!("parsing config file {}", path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => {
                Err(error).with_context(|| format!("reading config file {}", path.display()))
            }
        }
    }

    /// Writes a configuration file containing every default.
    ///
    /// # Arguments
    /// * `path` - File to create, along with its directory.
    /// * `overwrite` - Whether an existing file may be replaced.
    ///
    /// # Returns
    /// An error when the file exists and may not be replaced, or cannot be
    /// written.
    pub fn write_defaults(path: &Path, overwrite: bool) -> Result<()> {
        if path.exists() && !overwrite {
            bail!(
                "{} already exists; use --force to replace it",
                path.display()
            );
        }
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory)
                .with_context(|| format!("creating {}", directory.display()))?;
        }
        std::fs::write(path, toml::to_string_pretty(&Self::default())?)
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
        assert_eq!(parsed.storage.flush_interval_secs, 60);
    }

    #[test]
    fn min_modifiers_decides_what_is_recorded() {
        let with_minimum = |min_modifiers| PrivacyConfig { min_modifiers };
        assert!(with_minimum(0).allows(Modifiers::empty()));
        assert!(!with_minimum(1).allows(Modifiers::empty()));
        assert!(with_minimum(1).allows(Modifiers::CTRL));
        assert!(!with_minimum(2).allows(Modifiers::CTRL));
    }

    #[test]
    fn an_existing_file_is_only_replaced_on_request() {
        let path = std::env::temp_dir().join(format!("typetrace-config-{}", std::process::id()));
        std::fs::write(&path, "# my note\n").unwrap();
        assert!(Config::write_defaults(&path, false).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# my note\n");
        Config::write_defaults(&path, true).unwrap();
        assert!(Config::load(&path).is_ok());
        std::fs::remove_file(&path).unwrap();
    }
}
