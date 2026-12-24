//! Per-device reader threads feeding a shared event channel.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};

use evdev::{Device, EventSummary};

use super::{DeviceInfo, KeyAction, RawKeyEvent};

/// Stop flags of the running reader threads, keyed by device id.
type Running = Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>;

/// Keeps one reader thread per wanted device.
pub struct ReaderSet {
    sink: Sender<RawKeyEvent>,
    running: Running,
}

/// Why a reader stopped reading.
enum Exit {
    /// The device vanished or the channel closed.
    Ended,
    /// The device was deselected.
    Stopped,
}

impl ReaderSet {
    pub fn new(sink: Sender<RawKeyEvent>) -> Self {
        Self {
            sink,
            running: Running::default(),
        }
    }

    /// Returns true while no device is being read.
    pub fn is_empty(&self) -> bool {
        lock(&self.running).is_empty()
    }

    /// Attaches readers to wanted devices and stops readers of everything else.
    ///
    /// Stopping matters for `devices = "auto"`: when a remapper's virtual
    /// keyboard appears, the physical one must stop being counted.
    pub fn sync(&self, devices: &[DeviceInfo]) {
        let mut running = lock(&self.running);
        for (id, stop) in running.iter() {
            let wanted = devices.iter().any(|d| d.id == *id && d.wanted());
            stop.store(!wanted, Ordering::Relaxed);
        }
        for device in devices.iter().filter(|d| d.wanted()) {
            if let Entry::Vacant(slot) = running.entry(device.id)
                && let Some(stop) = self.spawn(device)
            {
                slot.insert(stop);
            }
        }
    }

    /// Starts a reader thread for `device`, returning its stop flag.
    fn spawn(&self, device: &DeviceInfo) -> Option<Arc<AtomicBool>> {
        let stop = Arc::new(AtomicBool::new(false));
        let (info, sink, running, flag) = (
            device.clone(),
            self.sink.clone(),
            Arc::clone(&self.running),
            Arc::clone(&stop),
        );

        let spawned = std::thread::Builder::new()
            .name(format!("typetrace-kbd-{}", device.id))
            .spawn(move || {
                while !deregister(&running, &info, &flag, &read_device(&info, &sink, &flag)) {}
                tracing::info!(device = %info.name, "stopped reading keyboard");
            });

        match spawned {
            Ok(_) => {
                tracing::info!(device = %device.name, node = %device.node.display(), "reading keyboard");
                Some(stop)
            }
            Err(err) => {
                tracing::error!(device = %device.name, %err, "failed to spawn reader thread");
                None
            }
        }
    }
}

/// Removes a finished reader from the set, returning false to keep reading.
///
/// Checked under the lock: a sync may have re-wanted the device between the
/// reader noticing its stop flag and getting here.
fn deregister(running: &Running, info: &DeviceInfo, stop: &AtomicBool, exit: &Exit) -> bool {
    let mut running = lock(running);
    if matches!(exit, Exit::Stopped) && !stop.load(Ordering::Relaxed) {
        return false;
    }
    running.remove(&info.id);
    true
}

fn lock(running: &Running) -> MutexGuard<'_, HashMap<u64, Arc<AtomicBool>>> {
    running
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Reads one device until it disappears, the channel closes, or `stop` is set.
fn read_device(info: &DeviceInfo, sink: &Sender<RawKeyEvent>, stop: &AtomicBool) -> Exit {
    let mut device = match Device::open(&info.node) {
        Ok(device) => device,
        Err(err) => {
            tracing::error!(device = %info.name, %err, "cannot open keyboard");
            return Exit::Ended;
        }
    };

    loop {
        let events = match device.fetch_events() {
            Ok(events) => events,
            Err(err) => {
                tracing::info!(device = %info.name, %err, "keyboard stream ended");
                return Exit::Ended;
            }
        };
        if stop.load(Ordering::Relaxed) {
            return Exit::Stopped;
        }

        for event in events {
            let EventSummary::Key(_, code, value) = event.destructure() else {
                continue;
            };
            let Some(action) = action_from_value(value) else {
                continue;
            };
            let raw = RawKeyEvent {
                device: info.id,
                code: code.0,
                action,
                at: event.timestamp(),
            };
            if sink.send(raw).is_err() {
                return Exit::Ended;
            }
        }
    }
}

/// Maps an evdev key value onto a key transition.
const fn action_from_value(value: i32) -> Option<KeyAction> {
    match value {
        0 => Some(KeyAction::Release),
        1 => Some(KeyAction::Press),
        2 => Some(KeyAction::Repeat),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_values_map_to_actions() {
        assert_eq!(action_from_value(0), Some(KeyAction::Release));
        assert_eq!(action_from_value(1), Some(KeyAction::Press));
        assert_eq!(action_from_value(2), Some(KeyAction::Repeat));
        assert_eq!(action_from_value(7), None);
    }
}
