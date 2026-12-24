use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use evdev::KeyCode;

use super::DeviceInfo;
use crate::config::DeviceSelection;

const HOTPLUG_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Lists the connected keyboards.
///
/// # Arguments
/// * `selection` - Decides which of them are marked as selected.
///
/// # Returns
/// Every keyboard, including unreadable and unselected ones, sorted by node.
pub fn discover(selection: &DeviceSelection) -> Result<Vec<DeviceInfo>> {
    let mut enumerator = udev::Enumerator::new().context("creating udev enumerator")?;
    enumerator
        .match_subsystem("input")
        .context("filtering udev subsystem")?;
    enumerator
        .match_property("ID_INPUT_KEYBOARD", "1")
        .context("filtering udev property")?;

    let mut keyboards: Vec<DeviceInfo> = enumerator
        .scan_devices()
        .context("scanning input devices")?
        .filter_map(|device| inspect(&device))
        .collect();
    keyboards.sort_by(|left, right| left.node.cmp(&right.node));
    apply_selection(&mut keyboards, selection);
    Ok(keyboards)
}

/// Checks whether an input device is a keyboard one can type on.
///
/// # Arguments
/// * `device` - An input device reported by udev.
///
/// # Returns
/// Its description, or `None` for devices without letter keys. A device that
/// may not be opened is assumed to be a keyboard and marked unreadable.
fn inspect(device: &udev::Device) -> Option<DeviceInfo> {
    let node = device.devnode()?;
    if !node.to_string_lossy().contains("/event") {
        return None;
    }
    let (name, readable) = match evdev::Device::open(node) {
        Ok(keyboard) => {
            let keys = keyboard.supported_keys()?;
            if !keys.contains(KeyCode::KEY_A) || !keys.contains(KeyCode::KEY_Z) {
                return None;
            }
            (keyboard.name().map(str::to_string), true)
        }
        Err(error) if error.kind() == ErrorKind::PermissionDenied => {
            (sysfs_name(device.syspath()), false)
        }
        Err(_) => return None,
    };
    Some(DeviceInfo {
        id: device.devnum()?,
        name: name.unwrap_or_else(|| "unknown keyboard".to_string()),
        node: node.to_path_buf(),
        is_virtual: device
            .syspath()
            .to_string_lossy()
            .contains("/devices/virtual/"),
        readable,
        selected: false,
    })
}

fn sysfs_name(syspath: &Path) -> Option<String> {
    let name = std::fs::read_to_string(syspath.join("device/name")).ok()?;
    Some(name.trim().to_string())
}

fn apply_selection(devices: &mut [DeviceInfo], selection: &DeviceSelection) {
    let has_virtual = devices
        .iter()
        .any(|device| device.is_virtual && device.readable);
    for device in devices {
        device.selected = match selection {
            DeviceSelection::All => true,
            DeviceSelection::Auto => !has_virtual || device.is_virtual,
            DeviceSelection::Named(patterns) => {
                let name = device.name.to_lowercase();
                patterns
                    .iter()
                    .any(|pattern| name.contains(&pattern.to_lowercase()))
            }
        };
    }
}

/// Rescans the keyboards whenever an input device is added or removed.
///
/// # Arguments
/// * `selection` - Decides which keyboards are marked as selected.
/// * `on_change` - Called with all connected keyboards after each change.
///
/// # Returns
/// Only an error, when udev cannot be monitored; otherwise it never returns.
pub fn watch_hotplug(
    selection: &DeviceSelection,
    mut on_change: impl FnMut(Vec<DeviceInfo>),
) -> Result<()> {
    let socket = udev::MonitorBuilder::new()
        .context("creating udev monitor")?
        .match_subsystem("input")
        .context("filtering udev monitor")?
        .listen()
        .context("listening for udev events")?;

    loop {
        let pending_changes = socket
            .iter()
            .filter(|event| {
                matches!(
                    event.event_type(),
                    udev::EventType::Add | udev::EventType::Remove
                )
            })
            .count();
        if pending_changes > 0 {
            match discover(selection) {
                Ok(devices) => on_change(devices),
                Err(error) => eprintln!("warning: rescanning keyboards failed: {error:#}"),
            }
        }
        std::thread::sleep(HOTPLUG_POLL_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn sample(name: &str, is_virtual: bool) -> DeviceInfo {
        DeviceInfo {
            id: 0,
            name: name.to_string(),
            node: PathBuf::from("/dev/input/event0"),
            is_virtual,
            readable: true,
            selected: false,
        }
    }

    #[test]
    fn auto_prefers_virtual_keyboard_when_present() {
        let mut devices = vec![sample("Physical", false), sample("keyd virtual", true)];
        apply_selection(&mut devices, &DeviceSelection::Auto);
        assert!(!devices[0].selected);
        assert!(devices[1].selected);
    }

    #[test]
    fn auto_takes_every_keyboard_without_a_remapper() {
        let mut devices = vec![sample("Internal", false), sample("USB", false)];
        apply_selection(&mut devices, &DeviceSelection::Auto);
        assert!(devices.iter().all(|device| device.selected));
    }

    #[test]
    fn named_selection_matches_case_insensitively() {
        let mut devices = vec![sample("Logitech K380", false), sample("Internal", false)];
        apply_selection(
            &mut devices,
            &DeviceSelection::Named(vec!["logitech".into()]),
        );
        assert!(devices[0].selected);
        assert!(!devices[1].selected);
    }
}
