//! Diagnostics for the setup problems that stop capture from working.

use std::fmt::Write as _;

use anyhow::Result;
use comfy_table::{Cell, ContentArrangement, Table, presets};

use crate::capture::{self, DeviceInfo};
use crate::config::Config;
use crate::daemon;
use crate::keymap::Interpreter;
use crate::paths::Paths;
use crate::pidfile;
use crate::store::{Scope, Store};

/// Outcome of a single diagnostic check.
enum Status {
    Ok(String),
    Warn(String),
    Fail(String),
}

impl Status {
    const fn marker(&self) -> &'static str {
        match self {
            Self::Ok(_) => "ok",
            Self::Warn(_) => "warn",
            Self::Fail(_) => "FAIL",
        }
    }

    fn detail(&self) -> &str {
        match self {
            Self::Ok(d) | Self::Warn(d) | Self::Fail(d) => d,
        }
    }
}

/// Runs every check and prints a report, returning false when capture cannot work.
pub fn run(paths: &Paths, config: &Config) -> bool {
    let checks = vec![
        ("config file", check_config(paths)),
        ("data directory", check_data_dir(paths)),
        ("keyboard layout", check_layout(config)),
        ("recording policy", check_policy(config)),
        ("keyboards visible", check_devices_visible(config)),
        ("keyboard access", check_device_access(config)),
        ("daemon", check_daemon(paths)),
        ("database", check_database(paths)),
    ];

    let mut table = Table::new();
    table.load_style(presets::UTF8_HORIZONTAL_ONLY);
    table.set_content_arrangement(ContentArrangement::Dynamic);
    table.set_header(vec![Cell::new(""), Cell::new("Check"), Cell::new("Detail")]);

    let mut healthy = true;
    for (name, status) in &checks {
        if matches!(status, Status::Fail(_)) {
            healthy = false;
        }
        table.add_row(vec![
            Cell::new(status.marker()),
            Cell::new(name),
            Cell::new(status.detail()),
        ]);
    }
    println!("{table}");

    if !healthy {
        println!();
        println!("To grant access to keyboards without running as root:");
        println!("  typetrace service udev-rule | sudo tee /etc/udev/rules.d/70-typetrace.rules");
        println!("  sudo groupadd -f typetrace && sudo usermod -aG typetrace $USER");
        println!("  sudo udevadm control --reload-rules && sudo udevadm trigger");
    }

    healthy
}

fn check_config(paths: &Paths) -> Status {
    if paths.config_file.exists() {
        Status::Ok(paths.config_file.display().to_string())
    } else {
        Status::Warn(format!("{} (using defaults)", paths.config_file.display()))
    }
}

fn check_data_dir(paths: &Paths) -> Status {
    match paths.ensure_data_dir() {
        Ok(()) => Status::Ok(paths.data_dir.display().to_string()),
        Err(err) => Status::Fail(format!("{}: {err}", paths.data_dir.display())),
    }
}

fn check_layout(config: &Config) -> Status {
    match Interpreter::new(&config.capture) {
        Ok(interpreter) => {
            let detail = format!(
                "{} — from {}",
                interpreter.layout_name(),
                interpreter.origin().describe()
            );
            if interpreter.origin().is_detected() {
                Status::Ok(detail)
            } else {
                Status::Warn(format!("{detail}; set capture.layout if this is wrong"))
            }
        }
        Err(err) => Status::Fail(err.to_string()),
    }
}

fn check_policy(config: &Config) -> Status {
    let privacy = &config.privacy;
    let mut detail = match privacy.min_modifiers {
        0 => "every key press is counted, including modifier keys".to_string(),
        n => format!(
            "only presses with at least {n} modifier(s); plain keys are discarded (set privacy.min_modifiers = 0 to count them)"
        ),
    };
    if !privacy.ignored_apps.is_empty() {
        let _ = write!(detail, ", {} app(s) ignored", privacy.ignored_apps.len());
    }
    Status::Ok(detail)
}

fn check_devices_visible(config: &Config) -> Status {
    match devices(config) {
        Err(err) => Status::Fail(err.to_string()),
        Ok(devices) if devices.is_empty() => {
            Status::Fail("no keyboards reported by udev".to_string())
        }
        Ok(devices) => Status::Ok(format!("{} keyboard(s) found", devices.len())),
    }
}

fn check_device_access(config: &Config) -> Status {
    let Ok(devices) = devices(config) else {
        return Status::Fail("could not enumerate keyboards".to_string());
    };
    let selected: Vec<_> = devices.iter().filter(|d| d.selected).collect();
    let readable = selected.iter().filter(|d| d.readable).count();

    if selected.is_empty() {
        return Status::Fail("no keyboards matched capture.devices".to_string());
    }
    if readable == 0 {
        return Status::Fail(format!(
            "{} selected keyboard(s), none readable; add yourself to a group with read access to /dev/input/event*",
            selected.len()
        ));
    }
    if readable < selected.len() {
        return Status::Warn(format!(
            "{readable} of {} selected keyboards readable",
            selected.len()
        ));
    }
    Status::Ok(format!("{readable} selected keyboard(s) readable"))
}

fn check_daemon(paths: &Paths) -> Status {
    pidfile::read_running(&paths.pid_file).map_or_else(
        || Status::Warn("not running; start it with `typetrace daemon`".to_string()),
        |pid| Status::Ok(format!("running with pid {pid}{}", last_activity(paths))),
    )
}

/// Describes how long ago the daemon last recorded a shortcut.
fn last_activity(paths: &Paths) -> String {
    let Ok(store) = Store::open_readonly(&paths.database) else {
        return String::new();
    };
    match store.last_activity() {
        Ok(Some(at)) => format!(", last shortcut {}", ago(daemon::now_secs() - at)),
        _ => String::new(),
    }
}

/// Formats a whole-second age as a compact human-readable duration.
fn ago(seconds: i64) -> String {
    match seconds {
        s if s < 0 => "just now".to_string(),
        s if s < 60 => format!("{s}s ago"),
        s if s < 3600 => format!("{}m ago", s / 60),
        s if s < 86_400 => format!("{}h ago", s / 3600),
        s => format!("{}d ago", s / 86_400),
    }
}

fn check_database(paths: &Paths) -> Status {
    if !paths.database.exists() {
        return Status::Warn("not created yet; it appears on the first flush".to_string());
    }
    let store = match Store::open_readonly(&paths.database) {
        Ok(store) => store,
        Err(err) => return Status::Fail(err.to_string()),
    };
    let everything = Scope {
        since: 0,
        app: None,
        chords: false,
    };
    match store.summary(&everything) {
        Ok(summary) => {
            let layout = store.get_meta("layout").ok().flatten().unwrap_or_default();
            Status::Ok(format!(
                "{} presses recorded across {} keys{}",
                summary.total,
                summary.distinct,
                if layout.is_empty() {
                    String::new()
                } else {
                    format!(", layout {layout}")
                }
            ))
        }
        Err(err) => Status::Fail(err.to_string()),
    }
}

fn devices(config: &Config) -> Result<Vec<DeviceInfo>> {
    capture::discover(&config.capture.devices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_render_in_the_largest_fitting_unit() {
        assert_eq!(ago(5), "5s ago");
        assert_eq!(ago(125), "2m ago");
        assert_eq!(ago(7_300), "2h ago");
        assert_eq!(ago(200_000), "2d ago");
    }
}
