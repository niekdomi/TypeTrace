use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use evdev::{Device, EventSummary};

use super::{CaptureEvent, DeviceInfo, KeyAction, RawKeyEvent};

type StopFlags = HashMap<u64, Arc<AtomicBool>>;

pub struct ReaderSet {
    event_sender: Sender<CaptureEvent>,
    stop_flags: Arc<Mutex<StopFlags>>,
}

impl ReaderSet {
    pub fn new(event_sender: Sender<CaptureEvent>) -> Self {
        Self {
            event_sender,
            stop_flags: Arc::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        lock(&self.stop_flags).is_empty()
    }

    /// Starts and stops reader threads to match the connected keyboards.
    ///
    /// # Arguments
    /// * `devices` - Every keyboard currently present. Those that are wanted are
    ///   read; readers of all others are told to stop.
    pub fn sync(&self, devices: &[DeviceInfo]) {
        let mut stop_flags = lock(&self.stop_flags);
        for (&device_id, stop_flag) in stop_flags.iter() {
            let wanted = devices
                .iter()
                .any(|device| device.id == device_id && device.wanted());
            stop_flag.store(!wanted, Ordering::Relaxed);
            if !wanted {
                let _ = self.event_sender.send(CaptureEvent::Detached { device_id });
            }
        }
        for device in devices.iter().filter(|device| device.wanted()) {
            if let Entry::Vacant(entry) = stop_flags.entry(device.id) {
                let reader = Reader {
                    device: device.clone(),
                    event_sender: self.event_sender.clone(),
                    stop_flag: Arc::default(),
                    stop_flags: Arc::clone(&self.stop_flags),
                };
                let stop_flag = Arc::clone(&reader.stop_flag);
                match std::thread::Builder::new().spawn(move || reader.run()) {
                    Ok(_) => {
                        eprintln!("reading {} at {}", device.name, device.node.display());
                        entry.insert(stop_flag);
                    }
                    Err(error) => {
                        eprintln!("error: starting a reader for {}: {error}", device.name);
                    }
                }
            }
        }
    }
}

enum ExitReason {
    Ended,
    StopRequested,
}

struct Reader {
    device: DeviceInfo,
    event_sender: Sender<CaptureEvent>,
    stop_flag: Arc<AtomicBool>,
    stop_flags: Arc<Mutex<StopFlags>>,
}

impl Reader {
    fn run(&self) {
        loop {
            let exit_reason = self.read_events();
            if self.unregister(&exit_reason) {
                eprintln!("stopped reading {}", self.device.name);
                return;
            }
        }
    }

    /// Forwards key events until the keyboard is lost or no longer wanted.
    ///
    /// # Returns
    /// Why reading ended.
    fn read_events(&self) -> ExitReason {
        let mut keyboard = match Device::open(&self.device.node) {
            Ok(keyboard) => keyboard,
            Err(error) => {
                eprintln!("error: opening {}: {error}", self.device.name);
                return ExitReason::Ended;
            }
        };

        loop {
            let input_events = match keyboard.fetch_events() {
                Ok(input_events) => input_events,
                Err(error) => {
                    eprintln!("lost {}: {error}", self.device.name);
                    return ExitReason::Ended;
                }
            };
            if self.stop_flag.load(Ordering::Relaxed) {
                return ExitReason::StopRequested;
            }

            for input_event in input_events {
                let EventSummary::Key(_, key_code, value) = input_event.destructure() else {
                    continue;
                };
                let Some(action) = action_from_value(value) else {
                    continue;
                };
                let key_event = RawKeyEvent {
                    device_id: self.device.id,
                    key_code: key_code.0,
                    action,
                    pressed_at: input_event.timestamp(),
                };
                if self
                    .event_sender
                    .send(CaptureEvent::Key(key_event))
                    .is_err()
                {
                    return ExitReason::Ended;
                }
            }
        }
    }

    /// Removes this reader from the set unless it is wanted again.
    ///
    /// # Arguments
    /// * `exit_reason` - Why reading ended.
    ///
    /// # Returns
    /// `false` when a requested stop was withdrawn and reading must go on.
    fn unregister(&self, exit_reason: &ExitReason) -> bool {
        let mut stop_flags = lock(&self.stop_flags);
        let stop_withdrawn = !self.stop_flag.load(Ordering::Relaxed);
        if matches!(exit_reason, ExitReason::StopRequested) && stop_withdrawn {
            return false;
        }
        let _ = self.event_sender.send(CaptureEvent::Detached {
            device_id: self.device.id,
        });
        stop_flags.remove(&self.device.id);
        true
    }
}

fn lock(stop_flags: &Mutex<StopFlags>) -> MutexGuard<'_, StopFlags> {
    stop_flags.lock().unwrap_or_else(PoisonError::into_inner)
}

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
