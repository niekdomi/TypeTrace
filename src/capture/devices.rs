//! Enumeration and hotplug tracking of keyboard input nodes via udev.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use evdev::KeyCode;

use super::DeviceInfo;
use crate::config::DeviceSelection;

/// How often the udev monitor socket is drained for hotplug events.
const HOTPLUG_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Derives a stable identifier for a device node.
pub fn device_id(node: &Path) -> u64 {
    let mut hasher = DefaultHasher::new();
    node.hash(&mut hasher);
    hasher.finish()
}

/// Lists every keyboard udev reports, marking readability and selection.
pub fn discover(selection: &DeviceSelection) -> Result<Vec<DeviceInfo>> {
    let mut enumerator = udev::Enumerator::new().context("creating udev enumerator")?;
    enumerator
        .match_subsystem("input")
        .context("filtering udev subsystem")?;

    let mut found = Vec::new();
    for device in enumerator
        .scan_devices()
        .context("scanning input devices")?
    {
        let Some(node) = device.devnode() else {
            continue;
        };
        if !node.to_string_lossy().contains("/event") {
            continue;
        }
        if device
            .property_value("ID_INPUT_KEYBOARD")
            .and_then(|v| v.to_str())
            != Some("1")
        {
            continue;
        }
        let Some(info) = inspect(node, device.syspath()) else {
            continue;
        };
        found.push(info);
    }

    found.sort_by(|a, b| a.node.cmp(&b.node));
    apply_selection(&mut found, selection);
    Ok(found)
}

/// Opens a node far enough to confirm it is a typing keyboard.
fn inspect(node: &Path, syspath: &Path) -> Option<DeviceInfo> {
    let is_virtual = syspath.to_string_lossy().contains("/devices/virtual/");
    let id = device_id(node);

    match evdev::Device::open(node) {
        Ok(device) => {
            let keys = device.supported_keys()?;
            if !keys.contains(KeyCode::KEY_A) || !keys.contains(KeyCode::KEY_Z) {
                return None;
            }
            Some(DeviceInfo {
                id,
                name: device.name().unwrap_or("unknown keyboard").to_string(),
                node: node.to_path_buf(),
                is_virtual,
                readable: true,
                selected: false,
            })
        }
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => Some(DeviceInfo {
            id,
            name: sysfs_name(syspath).unwrap_or_else(|| "unknown keyboard".to_string()),
            node: node.to_path_buf(),
            is_virtual,
            readable: false,
            selected: false,
        }),
        Err(_) => None,
    }
}

/// Reads a device name from sysfs when the event node cannot be opened.
fn sysfs_name(syspath: &Path) -> Option<String> {
    let mut path = PathBuf::from(syspath);
    path.push("device/name");
    let raw = std::fs::read_to_string(&path)
        .or_else(|_| std::fs::read_to_string(syspath.join("name")))
        .ok()?;
    Some(raw.trim().to_string())
}

/// Marks which of the discovered devices should actually be read.
fn apply_selection(devices: &mut [DeviceInfo], selection: &DeviceSelection) {
    match selection {
        DeviceSelection::All => devices.iter_mut().for_each(|d| d.selected = true),
        DeviceSelection::Named(patterns) => {
            for device in devices.iter_mut() {
                let name = device.name.to_lowercase();
                device.selected = patterns.iter().any(|p| name.contains(&p.to_lowercase()));
            }
        }
        DeviceSelection::Auto => {
            let has_virtual = devices.iter().any(|d| d.is_virtual && d.readable);
            for device in devices.iter_mut() {
                device.selected = !has_virtual || device.is_virtual;
            }
        }
    }
}

/// Polls udev for hotplug events, passing the rescanned keyboards to `on_change`.
///
/// The udev socket is non-blocking, so it is drained on an interval rather
/// than waited on. Only returns when the monitor cannot be set up.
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
        // Drain every pending event so one burst triggers one rescan.
        let changes = socket
            .iter()
            .filter(|event| {
                matches!(
                    event.event_type(),
                    udev::EventType::Add | udev::EventType::Remove
                )
            })
            .count();
        if changes > 0 {
            match discover(selection) {
                Ok(devices) => on_change(devices),
                Err(err) => tracing::warn!(%err, "rescanning keyboards failed"),
            }
        }
        std::thread::sleep(HOTPLUG_POLL_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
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
        assert!(devices.iter().all(|d| d.selected));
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
