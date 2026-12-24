use anyhow::Result;

use crate::capture::{self, DeviceInfo};
use crate::config::Config;
use crate::keymap::Interpreter;
use crate::paths::Paths;
use crate::pidfile;
use crate::store::Store;
use crate::table::new_table;

use super::daemon;

const UDEV_INSTRUCTIONS: &str = "
To grant access to keyboards without running as root:
  typetrace service udev-rule | sudo tee /etc/udev/rules.d/70-typetrace.rules
  sudo groupadd -f typetrace && sudo usermod -aG typetrace $USER
  sudo udevadm control --reload-rules && sudo udevadm trigger
Then log out and back in.";

enum Status {
    Healthy(String),
    Warning(String),
    Failure(String),
}

/// Prints whether the layout, the daemon and the keyboards are set up.
///
/// # Arguments
/// * `paths` - Where the daemon keeps its files.
/// * `config` - The settings the daemon would run with, or why they cannot be
///   used; the remaining checks then assume the defaults.
///
/// # Returns
/// `false` when a problem prevents keys from being recorded.
pub fn run(paths: &Paths, config: Result<Config>) -> bool {
    let (config, config_error) = match config {
        Ok(config) => (config, None),
        Err(error) => (Config::default(), Some(error)),
    };
    let devices = capture::discover(&config.capture.devices);
    let keyboards = check_keyboards(&devices);
    let access_denied = matches!(keyboards, Status::Failure(_));

    let config_status = config_error.map_or_else(
        || Status::Healthy(paths.config_file.display().to_string()),
        |error| Status::Failure(format!("{error:#}")),
    );
    let checks = [
        ("config", config_status),
        ("layout", check_layout(&config)),
        ("daemon", check_daemon(paths)),
        ("keyboards", keyboards),
    ];
    let healthy = !checks
        .iter()
        .any(|(_, status)| matches!(status, Status::Failure(_)));

    let mut check_table = new_table(&["", "Check", "Detail"]);
    for (name, status) in checks {
        let (marker, detail) = match status {
            Status::Healthy(detail) => ("ok", detail),
            Status::Warning(detail) => ("warn", detail),
            Status::Failure(detail) => ("FAIL", detail),
        };
        check_table.add_row([marker, name, &detail]);
    }
    println!("{check_table}");

    if let Ok(devices) = &devices
        && !devices.is_empty()
    {
        print_devices(devices);
    }
    if access_denied {
        println!("{UDEV_INSTRUCTIONS}");
    }
    healthy
}

fn print_devices(devices: &[DeviceInfo]) {
    let mut device_table = new_table(&["Keyboard", "Node", "Kind", "Access", "Tracked"]);
    for device in devices {
        device_table.add_row([
            device.name.clone(),
            device.node.display().to_string(),
            if device.is_virtual {
                "virtual"
            } else {
                "physical"
            }
            .to_string(),
            if device.readable {
                "readable"
            } else {
                "denied"
            }
            .to_string(),
            if device.selected { "yes" } else { "no" }.to_string(),
        ]);
    }
    println!("{device_table}");
}

fn check_layout(config: &Config) -> Status {
    match Interpreter::new(&config.capture) {
        Ok(interpreter) => {
            let origin = interpreter.origin();
            let detail = format!("{}, from {}", interpreter.layout_name(), origin.describe());
            if origin.is_detected() {
                Status::Healthy(detail)
            } else {
                Status::Warning(format!("{detail}; set capture.layout if this is wrong"))
            }
        }
        Err(error) => Status::Failure(format!("{error:#}")),
    }
}

fn check_keyboards(devices: &Result<Vec<DeviceInfo>>) -> Status {
    let devices = match devices {
        Ok(devices) => devices,
        Err(error) => return Status::Failure(format!("{error:#}")),
    };
    let selected_count = devices.iter().filter(|device| device.selected).count();
    let readable_count = devices.iter().filter(|device| device.wanted()).count();
    let detail = format!("{readable_count} of {selected_count} selected keyboards readable");

    if devices.is_empty() {
        Status::Failure("none reported by udev".to_string())
    } else if selected_count == 0 {
        Status::Failure("none match capture.devices".to_string())
    } else if readable_count == 0 {
        Status::Failure(detail)
    } else if readable_count < selected_count {
        Status::Warning(detail)
    } else {
        Status::Healthy(detail)
    }
}

fn check_daemon(paths: &Paths) -> Status {
    let Some(pid) = pidfile::read_running(&paths.pid_file) else {
        return Status::Warning(
            "not running; start it with `typetrace service install`".to_string(),
        );
    };
    match last_activity(paths) {
        Ok(Some(recorded_at)) => Status::Healthy(format!(
            "running with pid {pid}, last write {}",
            format_age(daemon::now_seconds() - recorded_at)
        )),
        Ok(None) => Status::Healthy(format!("running with pid {pid}, nothing recorded yet")),
        Err(error) => Status::Failure(format!("{error:#}")),
    }
}

fn last_activity(paths: &Paths) -> Result<Option<i64>> {
    Store::open_readonly(&paths.database)?.map_or(Ok(None), |store| store.last_activity())
}

fn format_age(age_seconds: i64) -> String {
    match age_seconds {
        ..0 => "just now".to_string(),
        0..60 => format!("{age_seconds}s ago"),
        60..3600 => format!("{}m ago", age_seconds / 60),
        3600..86_400 => format!("{}h ago", age_seconds / 3600),
        86_400.. => format!("{}d ago", age_seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_render_in_the_largest_fitting_unit() {
        assert_eq!(format_age(5), "5s ago");
        assert_eq!(format_age(125), "2m ago");
        assert_eq!(format_age(7_300), "2h ago");
        assert_eq!(format_age(200_000), "2d ago");
    }
}
