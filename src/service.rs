//! Generation of user-level service units and device permission rules.

use std::path::PathBuf;

use anyhow::{Context, Result};

use crate::paths::Paths;
use crate::pidfile;

/// The udev rule granting the `typetrace` group read access to keyboards.
pub const UDEV_RULE: &str = r#"# Grant the typetrace group read access to keyboard event devices.
# Install: typetrace service udev-rule | sudo tee /etc/udev/rules.d/70-typetrace.rules
SUBSYSTEM=="input", KERNEL=="event*", ENV{ID_INPUT_KEYBOARD}=="1", \
  RUN+="/usr/bin/setfacl -m g:typetrace:r /dev/input/%k"
"#;

/// Writes a systemd user unit that runs the daemon at login.
pub fn install() -> Result<()> {
    let exe = std::env::current_exe().context("locating the typetrace binary")?;
    let dir = unit_dir()?;
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("typetrace.service");

    let environment = match std::env::var_os("TYPETRACE_HOME") {
        Some(home) => {
            let home = std::path::absolute(home)?;
            let assignment = format!("TYPETRACE_HOME={}", home.display());
            format!("Environment={}\n", quote_for_unit(&assignment))
        }
        None => String::new(),
    };
    let unit = format!(
        "[Unit]\n\
         Description=typetrace keyboard shortcut tracker\n\
         After=graphical-session.target\n\
         \n\
         [Service]\n\
         Type=simple\n\
         {environment}ExecStart={} daemon\n\
         Restart=on-failure\n\
         RestartSec=5\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        quote_for_unit(&exe.display().to_string())
    );

    std::fs::write(&path, unit).with_context(|| format!("writing {}", path.display()))?;
    println!("Wrote {}", path.display());
    println!("Enable it with:");
    println!("  systemctl --user daemon-reload");
    println!("  systemctl --user enable --now typetrace.service");
    Ok(())
}

/// Removes the systemd user unit.
pub fn uninstall() -> Result<()> {
    let path = unit_dir()?.join("typetrace.service");
    match std::fs::remove_file(&path) {
        Ok(()) => println!("Removed {}", path.display()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            println!("No unit installed at {}", path.display());
        }
        Err(err) => return Err(err).with_context(|| format!("removing {}", path.display())),
    }
    println!("Run `systemctl --user daemon-reload` to apply.");
    Ok(())
}

/// Reports whether the daemon currently holds the pid file.
pub fn status(paths: &Paths) {
    match pidfile::read_running(&paths.pid_file) {
        Some(pid) => println!("typetrace daemon is running (pid {pid})"),
        None => println!("typetrace daemon is not running"),
    }
}

/// Quotes a value so systemd reads it as one literal word.
///
/// # Arguments
/// * `value` - Text without line breaks.
///
/// # Returns
/// The quoted value, with quotes, backslashes and specifiers escaped.
fn quote_for_unit(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    format!("\"{escaped}\"")
}

/// Locates the systemd user unit directory.
fn unit_dir() -> Result<PathBuf> {
    let dirs = directories::BaseDirs::new().context("no home directory available")?;
    Ok(dirs.config_dir().join("systemd/user"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_values_are_quoted_and_escaped() {
        assert_eq!(
            quote_for_unit("/opt/my tools/100%"),
            r#""/opt/my tools/100%%""#
        );
        assert_eq!(quote_for_unit(r#"a"b\c"#), r#""a\"b\\c""#);
    }
}
