use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};

pub struct PidFile(#[expect(dead_code, reason = "held for its lock")] File);

impl PidFile {
    /// Claims the pid file, so that only one daemon runs at a time.
    ///
    /// # Arguments
    /// * `path` - Location of the pid file.
    ///
    /// # Returns
    /// A guard that keeps the claim until it is dropped or the process ends, or
    /// an error when another daemon holds it.
    pub fn acquire(path: &Path) -> Result<Self> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .with_context(|| format!("opening pid file {}", path.display()))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => match read_pid(&mut file) {
                Some(pid) => bail!("typetrace daemon is already running with pid {pid}"),
                None => bail!("typetrace daemon is already running"),
            },
            Err(TryLockError::Error(error)) => {
                return Err(error).with_context(|| format!("locking {}", path.display()));
            }
        }
        file.set_len(0)?;
        write!(file, "{}", std::process::id())?;
        Ok(Self(file))
    }
}

/// Finds the running daemon.
///
/// # Arguments
/// * `path` - Location of the pid file.
///
/// # Returns
/// The daemon's process id, or `None` when no daemon is running.
pub fn read_running(path: &Path) -> Option<u32> {
    let mut file = File::open(path).ok()?;
    match file.try_lock_shared() {
        Err(TryLockError::WouldBlock) => read_pid(&mut file),
        _ => None,
    }
}

fn read_pid(file: &mut File) -> Option<u32> {
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    text.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_daemon_is_refused_while_the_first_holds_the_lock() {
        let path = std::env::temp_dir().join(format!("typetrace-pid-{}", std::process::id()));
        let held = PidFile::acquire(&path).unwrap();
        assert_eq!(read_running(&path), Some(std::process::id()));
        assert!(PidFile::acquire(&path).is_err());

        drop(held);
        assert_eq!(read_running(&path), None);
        assert!(PidFile::acquire(&path).is_ok());
        let _ = std::fs::remove_file(&path);
    }
}
