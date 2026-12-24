//! Resolution of the config, data and runtime locations used by the daemon.

use std::path::PathBuf;

use anyhow::{Context, Result};
use directories::ProjectDirs;

/// Filesystem locations owned by typetrace.
#[derive(Debug, Clone)]
pub struct Paths {
    pub config_file: PathBuf,
    pub data_dir: PathBuf,
    pub database: PathBuf,
    pub pid_file: PathBuf,
}

impl Paths {
    /// Resolves platform-standard locations, honouring `TYPETRACE_HOME` when set.
    pub fn resolve() -> Result<Self> {
        if let Some(home) = std::env::var_os("TYPETRACE_HOME") {
            let root = PathBuf::from(home);
            return Ok(Self {
                config_file: root.join("config.toml"),
                database: root.join("typetrace.db"),
                pid_file: root.join("typetrace.pid"),
                data_dir: root,
            });
        }

        let dirs = ProjectDirs::from("", "", "typetrace")
            .context("no home directory available to locate typetrace data")?;
        let data_dir = dirs.data_dir().to_path_buf();
        Ok(Self {
            config_file: dirs.config_dir().join("config.toml"),
            database: data_dir.join("typetrace.db"),
            pid_file: data_dir.join("typetrace.pid"),
            data_dir,
        })
    }

    /// Creates the data directory if it does not exist.
    pub fn ensure_data_dir(&self) -> Result<()> {
        std::fs::create_dir_all(&self.data_dir)
            .with_context(|| format!("creating data directory {}", self.data_dir.display()))
    }
}
