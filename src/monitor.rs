//! Live view of how key events are being interpreted.

use std::collections::HashMap;
use std::io::Write;

use std::sync::mpsc::channel;

use anyhow::Result;

use crate::capture::{self, KeyAction, RawKeyEvent};
use crate::cli::MonitorArgs;
use crate::config::Config;
use crate::filter::Filter;
use crate::keymap::{Interpretation, Interpreter};
use crate::model::Chord;

/// Streams every key event and its interpretation to stdout.
pub fn run(config: &Config, args: &MonitorArgs) -> Result<()> {
    let mut interpreter = Interpreter::new(&config.capture)?;
    let filter = Filter::new(&config.privacy);
    let selection = config.capture.devices.clone();

    let names: HashMap<u64, String> = capture::discover(&selection)?
        .into_iter()
        .filter(capture::DeviceInfo::wanted)
        .map(|device| (device.id, device.name))
        .collect();

    println!(
        "Layout: {} (from {})",
        interpreter.layout_name(),
        interpreter.origin().describe()
    );
    for name in names.values() {
        println!("Reading: {name}");
    }
    if names.is_empty() {
        println!("Reading: nothing — run `typetrace doctor`");
    }
    println!("Every keystroke is printed below. Nothing is recorded. Press Ctrl+C to stop.");
    println!();
    println!(
        "{:>5}  {:<18} {:<8} {:<14} {:<10} {:<18} result",
        "code", "scancode", "action", "keysym (label)", "mods", "chord"
    );

    let (tx, rx) = channel();
    let capture = std::thread::Builder::new()
        .name("typetrace-capture".into())
        .spawn(move || capture::run(&selection, tx))?;

    let mut stdout = std::io::stdout();
    for event in rx {
        let seen = interpreter.inspect(&event);
        if args.chords && seen.chord.is_none() {
            continue;
        }
        let line = format(&event, &seen, &filter, &names);
        writeln!(stdout, "{line}")?;
        stdout.flush()?;
    }
    match capture.join() {
        Ok(result) => result,
        Err(_) => anyhow::bail!("capture thread panicked"),
    }
}

/// Renders one interpreted event as a table row.
fn format(
    event: &RawKeyEvent,
    seen: &Interpretation,
    filter: &Filter,
    names: &HashMap<u64, String>,
) -> String {
    let action = match event.action {
        KeyAction::Press => "press",
        KeyAction::Release => "release",
        KeyAction::Repeat => "repeat",
    };
    let mods = if seen.mods.is_empty() {
        "-".to_string()
    } else {
        seen.mods.to_string()
    };
    let keysym = if seen.keysym == seen.base_symbol {
        seen.keysym.clone()
    } else {
        format!("{} ({})", seen.keysym, seen.base_symbol)
    };
    let chord = seen
        .chord
        .as_ref()
        .map_or_else(|| "-".to_string(), Chord::canonical);
    let result = describe(event, seen, filter, names);

    format!(
        "{:>5}  {:<18} {:<8} {:<14} {:<10} {:<18} {}",
        event.code,
        scancode_name(event.code),
        action,
        keysym,
        mods,
        chord,
        result
    )
}

/// Explains what the daemon would do with this event.
fn describe(
    event: &RawKeyEvent,
    seen: &Interpretation,
    filter: &Filter,
    names: &HashMap<u64, String>,
) -> String {
    let device = names
        .get(&event.device)
        .map(|name| format!(" [{name}]"))
        .unwrap_or_default();

    let resync = if seen.resynced { " +resync" } else { "" };
    let verdict = match (&seen.chord, event.action) {
        (_, KeyAction::Repeat) => "ignored (key repeat)",
        (Some(chord), KeyAction::Press) if filter.accepts(chord, None) => "would record",
        (Some(_), KeyAction::Press) => "would skip (too few modifiers)",
        _ => "-",
    };
    format!("{verdict}{resync}{device}")
}

/// Names a scancode using the Linux input event code table.
fn scancode_name(code: u16) -> String {
    format!("{:?}", evdev::KeyCode::new(code))
}
