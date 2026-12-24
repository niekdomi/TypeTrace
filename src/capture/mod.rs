//! evdev keyboard capture, reading `/dev/input/event*` below the display server.
//!
//! Events carry hardware scancodes; translating them into symbols is the job
//! of [`crate::keymap`].

mod devices;
mod reader;

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::SystemTime;

use anyhow::{Context, Result};

use crate::config::DeviceSelection;

pub use devices::discover;

/// Whether a key went down, came up, or repeated while held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Press,
    Release,
    Repeat,
}

/// A single untranslated key transition from one keyboard.
#[derive(Debug, Clone)]
pub struct RawKeyEvent {
    pub device_id: u64,
    pub key_code: u16,
    pub action: KeyAction,
    pub pressed_at: SystemTime,
}

#[derive(Debug, Clone)]
pub enum CaptureEvent {
    Key(RawKeyEvent),
    Detached { device_id: u64 },
}

/// A keyboard udev reports, whether or not it is usable.
#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub id: u64,
    pub name: String,
    pub node: PathBuf,
    pub is_virtual: bool,
    pub readable: bool,
    pub selected: bool,
}

impl DeviceInfo {
    /// Whether this device should have a reader attached.
    pub const fn wanted(&self) -> bool {
        self.selected && self.readable
    }
}

/// Streams key events from the selected keyboards into `sink`, following hotplug.
///
/// Only returns on failure: a closed sink ends the readers, not this loop.
pub fn run(selection: &DeviceSelection, event_sender: Sender<CaptureEvent>) -> Result<()> {
    let readers = reader::ReaderSet::new(event_sender);
    readers.sync(&discover(selection).context("enumerating keyboards")?);
    if readers.is_empty() {
        eprintln!("warning: no readable keyboards found; run `typetrace doctor` for help");
    }
    devices::watch_hotplug(selection, |devices| readers.sync(&devices))
}
