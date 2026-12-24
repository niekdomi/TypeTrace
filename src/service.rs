use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, ensure};

pub const UDEV_RULE: &str = r#"# Grant the typetrace group read access to keyboard event devices.
# Install: typetrace service udev-rule | sudo tee /etc/udev/rules.d/70-typetrace.rules
SUBSYSTEM=="input", KERNEL=="event*", ENV{ID_INPUT_KEYBOARD}=="1", \
  RUN+="/usr/bin/setfacl -m g:typetrace:r /dev/input/%k"
"#;

const UNIT_NAME: &str = "typetrace.service";

/// Installs a systemd user unit for this executable, then enables and starts it.
///
/// # Returns
/// An error when the unit cannot be written or systemd refuses it.
pub fn install() -> Result<()> {
    let executable = std::env::current_exe().context("locating the typetrace binary")?;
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
         \n\
         [Service]\n\
         {environment}ExecStart={} daemon\n\
         Restart=on-failure\n\
         RestartSec=5\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        quote_for_unit(&executable.display().to_string())
    );

    let path = unit_path()?;
    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory)
            .with_context(|| format!("creating {}", directory.display()))?;
    }
    std::fs::write(&path, unit).with_context(|| format!("writing {}", path.display()))?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", UNIT_NAME])?;
    systemctl(&["restart", UNIT_NAME])?;
    println!("Installed and started {}", path.display());
    println!("Run `typetrace doctor` to check that keys can be recorded.");
    Ok(())
}

pub fn uninstall() -> Result<()> {
    let path = unit_path()?;
    if !path.exists() {
        println!("No service installed at {}", path.display());
        return Ok(());
    }
    systemctl(&["disable", "--now", UNIT_NAME])?;
    std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
    systemctl(&["daemon-reload"])?;
    println!("Stopped and removed {}", path.display());
    Ok(())
}

fn systemctl(arguments: &[&str]) -> Result<()> {
    let status = Command::new("systemctl")
        .arg("--user")
        .args(arguments)
        .status()
        .context("running systemctl")?;
    ensure!(
        status.success(),
        "systemctl --user {} failed",
        arguments.join(" ")
    );
    Ok(())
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

fn unit_path() -> Result<PathBuf> {
    let directories = directories::BaseDirs::new().context("no home directory available")?;
    Ok(directories
        .config_dir()
        .join("systemd/user")
        .join(UNIT_NAME))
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
