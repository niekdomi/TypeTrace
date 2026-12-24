use std::path::PathBuf;

use anyhow::{Context, Result};
use directories::ProjectDirs;

#[derive(Debug, Clone)]
pub struct Paths {
    pub config_file: PathBuf,
    pub data_directory: PathBuf,
    pub database: PathBuf,
    pub pid_file: PathBuf,
}

impl Paths {
    /// Locates the files typetrace uses.
    ///
    /// # Returns
    /// Paths below `TYPETRACE_HOME` when it is set, otherwise the XDG standard
    /// locations.
    pub fn resolve() -> Result<Self> {
        if let Some(home) = std::env::var_os("TYPETRACE_HOME") {
            let root = PathBuf::from(home);
            return Ok(Self {
                config_file: root.join("config.toml"),
                database: root.join("typetrace.db"),
                pid_file: root.join("typetrace.pid"),
                data_directory: root,
            });
        }

        let directories = ProjectDirs::from("", "", "typetrace")
            .context("no home directory available to locate typetrace data")?;
        let data_directory = directories.data_dir().to_path_buf();
        Ok(Self {
            config_file: directories.config_dir().join("config.toml"),
            database: data_directory.join("typetrace.db"),
            pid_file: data_directory.join("typetrace.pid"),
            data_directory,
        })
    }

    pub fn create_data_directory(&self) -> Result<()> {
        std::fs::create_dir_all(&self.data_directory)
            .with_context(|| format!("creating data directory {}", self.data_directory.display()))
    }
}
