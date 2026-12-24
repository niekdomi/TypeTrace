use std::collections::HashMap;
use std::io::Write;
use std::sync::mpsc::channel;

use anyhow::{Context, Result, bail};

use crate::capture::{self, CaptureEvent, KeyAction, RawKeyEvent};
use crate::cli::MonitorArgs;
use crate::config::{Config, PrivacyConfig};
use crate::keymap::{Interpretation, Interpreter};
use crate::model::Chord;

/// Prints every key event and how it is interpreted, without recording it.
///
/// # Arguments
/// * `config` - The settings the daemon would run with.
/// * `arguments` - Which events to print.
///
/// # Returns
/// An error when capturing or printing fails; otherwise it runs until killed.
pub fn run(config: &Config, arguments: &MonitorArgs) -> Result<()> {
    let mut interpreter = Interpreter::new(&config.capture)?;
    let device_selection = config.capture.devices.clone();

    let device_names: HashMap<u64, String> = capture::discover(&device_selection)?
        .into_iter()
        .filter(capture::DeviceInfo::wanted)
        .map(|device| (device.id, device.name))
        .collect();

    println!(
        "Layout: {} (from {})",
        interpreter.layout_name(),
        interpreter.origin().describe()
    );
    for device_name in device_names.values() {
        println!("Reading: {device_name}");
    }
    if device_names.is_empty() {
        println!("Reading: nothing, run `typetrace doctor`");
    }
    println!("Keystrokes are printed below. Nothing is recorded. Press Ctrl+C to stop.");
    println!();
    println!(
        "{:>5}  {:<18} {:<8} {:<14} {:<10} {:<18} result",
        "code", "scancode", "action", "keysym (label)", "mods", "chord"
    );

    let (event_sender, event_receiver) = channel();
    let capture_thread = std::thread::Builder::new()
        .name("typetrace-capture".into())
        .spawn(move || capture::run(&device_selection, event_sender))
        .context("spawning capture thread")?;

    let mut stdout = std::io::stdout();
    for capture_event in event_receiver {
        let event = match capture_event {
            CaptureEvent::Key(event) => event,
            CaptureEvent::Detached { device_id } => {
                interpreter.release_device(device_id);
                continue;
            }
        };
        let interpretation = interpreter.interpret(&event);
        let is_combination = interpretation
            .chord
            .as_ref()
            .is_some_and(|chord| !chord.modifiers.is_empty());
        if arguments.chords && !is_combination {
            continue;
        }
        let device_name = device_names.get(&event.device_id).map(String::as_str);
        let line = format_event(&event, &interpretation, &config.privacy, device_name);
        writeln!(stdout, "{line}")?;
        stdout.flush()?;
    }
    match capture_thread.join() {
        Ok(result) => result,
        Err(_) => bail!("capture thread panicked"),
    }
}

/// Lays out one event as a table row.
///
/// # Arguments
/// * `event` - The event as it was read.
/// * `interpretation` - What the interpreter made of it.
/// * `privacy` - Rules deciding whether the daemon would record it.
/// * `device_name` - Keyboard it came from, when known.
///
/// # Returns
/// The row, matching the header printed by [`run`].
fn format_event(
    event: &RawKeyEvent,
    interpretation: &Interpretation,
    privacy: &PrivacyConfig,
    device_name: Option<&str>,
) -> String {
    let action = match event.action {
        KeyAction::Press => "press",
        KeyAction::Release => "release",
        KeyAction::Repeat => "repeat",
    };
    let modifiers = if interpretation.modifiers.is_empty() {
        "-".to_string()
    } else {
        interpretation.modifiers.names().join("+")
    };
    let keysym_name = &interpretation.keysym_name;
    let unshifted_keysym_name = &interpretation.unshifted_keysym_name;
    let keysym = if keysym_name == unshifted_keysym_name {
        keysym_name.clone()
    } else {
        format!("{keysym_name} ({unshifted_keysym_name})")
    };
    let chord_name = interpretation
        .chord
        .as_ref()
        .map_or_else(|| "-".to_string(), Chord::canonical_name);
    let verdict = match &interpretation.chord {
        Some(chord) if privacy.allows(chord.modifiers) => "would record",
        Some(_) => "would skip (too few modifiers)",
        None if event.action == KeyAction::Repeat => "ignored (key repeat)",
        None => "-",
    };
    let recovered = if interpretation.recovered_press {
        " +resync"
    } else {
        ""
    };
    let device = device_name.map_or_else(String::new, |name| format!(" [{name}]"));

    format!(
        "{:>5}  {:<18} {action:<8} {keysym:<14} {modifiers:<10} {chord_name:<18} {verdict}{recovered}{device}",
        event.key_code,
        format!("{:?}", evdev::KeyCode::new(event.key_code)),
    )
}
