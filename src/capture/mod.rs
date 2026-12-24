mod devices;
mod reader;

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::SystemTime;

use anyhow::{Context, Result};

use crate::config::DeviceSelection;

pub use devices::discover;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Press,
    Release,
    Repeat,
}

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
    pub const fn wanted(&self) -> bool {
        self.selected && self.readable
    }
}

/// Streams key events from the selected keyboards, including ones plugged in
/// later.
///
/// # Arguments
/// * `selection` - Which keyboards to read.
/// * `event_sender` - Receives every key event and every lost keyboard.
///
/// # Returns
/// Only an error; it runs until capturing fails or the process ends.
pub fn run(selection: &DeviceSelection, event_sender: Sender<CaptureEvent>) -> Result<()> {
    let readers = reader::ReaderSet::new(event_sender);
    readers.sync(&discover(selection).context("enumerating keyboards")?);
    if readers.is_empty() {
        eprintln!("warning: no readable keyboards found; run `typetrace doctor` for help");
    }
    devices::watch_hotplug(selection, |devices| readers.sync(&devices))
}
