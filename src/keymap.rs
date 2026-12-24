//! Translation of hardware scancodes into modifier-aware chords.
//!
//! Scancodes carry no layout information, so an xkb state machine is driven
//! from the raw press and release stream to recover modifiers and symbols.

use std::collections::HashSet;

use anyhow::{Context, Result};
use xkbcommon::xkb;

use crate::capture::{KeyAction, RawKeyEvent};
use crate::config::CaptureConfig;
use crate::layout::{self, Origin};
use crate::model::{Chord, KeyId, Modifiers};

/// Offset between Linux evdev scancodes and xkb keycodes.
const EVDEV_OFFSET: u32 = 8;

const MODIFIER_KEYSYMS: &[u32] = &[
    xkb::keysyms::KEY_Shift_L,
    xkb::keysyms::KEY_Shift_R,
    xkb::keysyms::KEY_Control_L,
    xkb::keysyms::KEY_Control_R,
    xkb::keysyms::KEY_Alt_L,
    xkb::keysyms::KEY_Alt_R,
    xkb::keysyms::KEY_Meta_L,
    xkb::keysyms::KEY_Meta_R,
    xkb::keysyms::KEY_Super_L,
    xkb::keysyms::KEY_Super_R,
    xkb::keysyms::KEY_Hyper_L,
    xkb::keysyms::KEY_Hyper_R,
    xkb::keysyms::KEY_Caps_Lock,
    xkb::keysyms::KEY_Shift_Lock,
    xkb::keysyms::KEY_Num_Lock,
    xkb::keysyms::KEY_ISO_Level3_Shift,
    xkb::keysyms::KEY_ISO_Level5_Shift,
];

/// Converts an xkb keysym name into a short label suitable for a key cap.
///
/// Printable keys resolve to the character the layout actually produces; the
/// rest fall back to a conventional abbreviation.
pub fn display_label(name: &str) -> String {
    let short = match name {
        "Escape" => Some("Esc"),
        "BackSpace" => Some("\u{232b}"),
        "Return" | "KP_Enter" => Some("\u{23ce}"),
        "Caps_Lock" => Some("Caps"),
        "Shift_L" | "Shift_R" => Some("Shift"),
        "Control_L" | "Control_R" => Some("Ctrl"),
        "Alt_L" | "Alt_R" => Some("Alt"),
        "Super_L" | "Super_R" => Some("Super"),
        "ISO_Level3_Shift" => Some("AltGr"),
        "Num_Lock" => Some("Num"),
        "space" => Some("space"),
        _ => None,
    };
    if let Some(short) = short {
        return short.to_string();
    }

    let sym = xkb::keysym_from_name(name, xkb::KEYSYM_NO_FLAGS);
    let text = xkb::keysym_to_utf8(sym);
    let text = text.trim_end_matches('\0');
    if !text.is_empty() && !text.chars().any(char::is_control) {
        return text.to_string();
    }
    name.to_string()
}

/// How a single event was interpreted, for diagnostics.
#[derive(Debug, Clone)]
pub struct Interpretation {
    /// The keysym the current modifier state maps this key to.
    pub keysym: String,
    /// The unshifted keysym used as the chord's stable label.
    pub base_symbol: String,
    /// Modifiers effective at the moment the key was pressed.
    pub mods: Modifiers,
    /// The chord produced, if any.
    pub chord: Option<Chord>,
    /// Whether this event corrected a key the state machine had missed.
    pub resynced: bool,
}

/// Turns a stream of raw key events into chords using the active layout.
pub struct Interpreter {
    keymap: xkb::Keymap,
    state: xkb::State,
    origin: Origin,
    /// Keys currently down, per keyboard, since every keyboard feeds one state.
    held: HashSet<(u64, u16)>,
}

impl Interpreter {
    /// Detects the layout, compiles it and prepares an empty modifier state.
    pub fn new(config: &CaptureConfig) -> Result<Self> {
        let detected = layout::resolve(config);
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let names = &detected.names;

        let keymap = xkb::Keymap::new_from_names(
            &context,
            names.rules.as_str(),
            names.model.as_str(),
            names.layout.as_str(),
            names.variant.as_str(),
            names.options.clone(),
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .with_context(|| {
            format!(
                "compiling xkb keymap for layout {:?} (from {})",
                names.layout,
                detected.origin.describe()
            )
        })?;

        let state = xkb::State::new(&keymap);
        Ok(Self {
            keymap,
            state,
            origin: detected.origin,
            held: HashSet::new(),
        })
    }

    /// Describes the layout currently in use.
    pub fn layout_name(&self) -> String {
        match self.keymap.num_layouts() {
            0 => "unknown".to_string(),
            _ => self.keymap.layout_get_name(0).to_string(),
        }
    }

    /// The unshifted label for a scancode, whatever is currently held.
    pub fn label_for(&self, code: u16) -> String {
        let keycode = xkb::Keycode::new(u32::from(code) + EVDEV_OFFSET);
        let fallback = self.state.key_get_one_sym(keycode);
        self.symbol_for(keycode, fallback)
    }

    /// Where the active layout was discovered.
    pub const fn origin(&self) -> &Origin {
        &self.origin
    }

    /// Feeds one event, returning a chord when a non-modifier key was pressed.
    pub fn feed(&mut self, event: &RawKeyEvent) -> Option<Chord> {
        self.inspect(event).chord
    }

    /// Feeds one event and reports every step of its interpretation.
    ///
    /// This is the same path [`Interpreter::feed`] takes, so diagnostics can
    /// never disagree with what the daemon records.
    pub fn inspect(&mut self, event: &RawKeyEvent) -> Interpretation {
        let keycode = xkb::Keycode::new(u32::from(event.code) + EVDEV_OFFSET);
        let sym = self.state.key_get_one_sym(keycode);
        let base_symbol = self.symbol_for(keycode, sym);
        let mods = self.active_modifiers();
        let is_modifier = MODIFIER_KEYSYMS.contains(&sym.raw());

        let mut resynced = false;
        let chord = match event.action {
            KeyAction::Repeat => {
                resynced = self.press(keycode, event);
                None
            }
            KeyAction::Release => {
                if self.held.remove(&(event.device, event.code)) && !self.is_held(event.code) {
                    self.state.update_key(keycode, xkb::KeyDirection::Up);
                }
                None
            }
            KeyAction::Press => {
                let held = if is_modifier {
                    Modifiers::empty()
                } else {
                    mods
                };
                let chord = Some(Chord::new(held, KeyId(event.code), base_symbol.clone()));
                self.press(keycode, event);
                chord
            }
        };

        Interpretation {
            keysym: xkb::keysym_get_name(sym),
            base_symbol,
            mods,
            chord,
            resynced,
        }
    }

    /// Marks a key as held, returning true when the state machine had missed it.
    ///
    /// A repeat proves the key is still down, so it recovers presses that
    /// happened before this device was attached.
    fn press(&mut self, keycode: xkb::Keycode, event: &RawKeyEvent) -> bool {
        let already_down = self.is_held(event.code);
        if !self.held.insert((event.device, event.code)) {
            return false;
        }
        if !already_down {
            self.state.update_key(keycode, xkb::KeyDirection::Down);
        }
        true
    }

    /// Whether any keyboard is holding the key with this scancode.
    fn is_held(&self, code: u16) -> bool {
        self.held.iter().any(|&(_, held)| held == code)
    }

    /// Reads the effective modifier set from the xkb state.
    fn active_modifiers(&self) -> Modifiers {
        let mut mods = Modifiers::empty();
        let effective = xkb::STATE_MODS_EFFECTIVE;
        for (name, flag) in [
            (xkb::MOD_NAME_CTRL, Modifiers::CTRL),
            (xkb::MOD_NAME_ALT, Modifiers::ALT),
            (xkb::MOD_NAME_SHIFT, Modifiers::SHIFT),
            (xkb::MOD_NAME_LOGO, Modifiers::SUPER),
            (xkb::MOD_NAME_ISO_LEVEL3_SHIFT, Modifiers::ALTGR),
        ] {
            if self.state.mod_name_is_active(name, effective) {
                mods |= flag;
            }
        }
        mods
    }

    /// Names the key by its unshifted symbol so chords stay stable across levels.
    fn symbol_for(&self, keycode: xkb::Keycode, fallback: xkb::Keysym) -> String {
        let layout = self.state.key_get_layout(keycode);
        let base = self.keymap.key_get_syms_by_level(keycode, layout, 0);
        let sym = base.first().copied().unwrap_or(fallback);
        xkb::keysym_get_name(sym)
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;

    fn press(code: u16) -> RawKeyEvent {
        RawKeyEvent {
            device: 0,
            code,
            action: KeyAction::Press,
            at: SystemTime::now(),
        }
    }

    fn release(code: u16) -> RawKeyEvent {
        RawKeyEvent {
            device: 0,
            code,
            action: KeyAction::Release,
            at: SystemTime::now(),
        }
    }

    const KEY_C: u16 = 46;
    const KEY_LEFTCTRL: u16 = 29;
    const KEY_LEFTSHIFT: u16 = 42;

    fn us_interpreter() -> Interpreter {
        interpreter_for("us", None)
    }

    fn interpreter_for(layout: &str, variant: Option<&str>) -> Interpreter {
        let config = CaptureConfig {
            layout: Some(layout.into()),
            variant: variant.map(str::to_string),
            ..CaptureConfig::default()
        };
        Interpreter::new(&config).expect("layout compiles")
    }

    #[test]
    fn modifier_presses_are_recorded_as_their_own_key() {
        let mut interp = us_interpreter();
        let chord = interp
            .feed(&press(KEY_LEFTCTRL))
            .expect("modifier recorded");
        assert_eq!(chord.canonical(), "Control_L");
        assert_eq!(chord.mods, Modifiers::empty());
    }

    #[test]
    fn a_modifier_pressed_while_another_is_held_records_no_modifiers() {
        let mut interp = us_interpreter();
        interp.feed(&press(KEY_LEFTCTRL));
        let chord = interp
            .feed(&press(KEY_LEFTSHIFT))
            .expect("modifier recorded");
        assert_eq!(chord.mods, Modifiers::empty());
    }

    #[test]
    fn shift_and_the_key_it_modifies_are_separate_rows() {
        let mut interp = us_interpreter();
        let shift = interp.feed(&press(KEY_LEFTSHIFT)).expect("shift recorded");
        let letter = interp.feed(&press(KEY_C)).expect("letter recorded");
        assert_eq!(shift.canonical(), "Shift_L");
        assert_eq!(letter.canonical(), "Shift+c");
        assert_eq!(letter.key, KeyId(KEY_C));
    }

    #[test]
    fn held_modifier_is_reflected_in_the_chord() {
        let mut interp = us_interpreter();
        interp.feed(&press(KEY_LEFTCTRL));
        let chord = interp.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.mods, Modifiers::CTRL);
        assert_eq!(chord.canonical(), "Ctrl+c");
    }

    #[test]
    fn releasing_a_modifier_clears_it() {
        let mut interp = us_interpreter();
        interp.feed(&press(KEY_LEFTCTRL));
        interp.feed(&release(KEY_LEFTCTRL));
        let chord = interp.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.mods, Modifiers::empty());
    }

    #[test]
    fn shift_does_not_change_the_symbol() {
        let mut interp = us_interpreter();
        interp.feed(&press(KEY_LEFTCTRL));
        interp.feed(&press(KEY_LEFTSHIFT));
        let chord = interp.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.canonical(), "Ctrl+Shift+c");
    }

    #[test]
    fn the_same_scancode_resolves_differently_per_layout() {
        const KEY_Y: u16 = 21;

        let mut us_layout = interpreter_for("us", None);
        us_layout.feed(&press(KEY_LEFTCTRL));
        let chord = us_layout.feed(&press(KEY_Y)).expect("chord emitted");
        assert_eq!(chord.canonical(), "Ctrl+y");
        assert_eq!(chord.key, KeyId(KEY_Y));

        let mut swiss_layout = interpreter_for("ch", Some("de_nodeadkeys"));
        swiss_layout.feed(&press(KEY_LEFTCTRL));
        let chord = swiss_layout.feed(&press(KEY_Y)).expect("chord emitted");
        assert_eq!(chord.canonical(), "Ctrl+z");
        assert_eq!(chord.key, KeyId(KEY_Y));
    }

    #[test]
    fn repeats_never_produce_a_chord() {
        let mut interp = us_interpreter();
        let repeat = RawKeyEvent {
            action: KeyAction::Repeat,
            ..press(KEY_C)
        };
        assert!(interp.feed(&repeat).is_none());
    }

    fn repeat_of(code: u16) -> RawKeyEvent {
        RawKeyEvent {
            action: KeyAction::Repeat,
            ..press(code)
        }
    }

    #[test]
    fn an_unmatched_release_cannot_leave_a_modifier_stuck() {
        let mut interp = us_interpreter();
        interp.feed(&release(KEY_LEFTCTRL));
        interp.feed(&release(KEY_LEFTCTRL));
        let chord = interp.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.mods, Modifiers::empty());
    }

    #[test]
    fn a_repeat_recovers_a_modifier_whose_press_was_missed() {
        let mut interp = us_interpreter();
        let seen = interp.inspect(&repeat_of(KEY_LEFTSHIFT));
        assert!(seen.resynced);

        let chord = interp.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.mods, Modifiers::SHIFT);
    }

    #[test]
    fn a_recovered_modifier_still_releases_normally() {
        let mut interp = us_interpreter();
        interp.feed(&repeat_of(KEY_LEFTSHIFT));
        interp.feed(&release(KEY_LEFTSHIFT));
        let chord = interp.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.mods, Modifiers::empty());
    }

    #[test]
    fn a_modifier_stays_held_while_another_keyboard_holds_it() {
        let on = |device, event: RawKeyEvent| RawKeyEvent { device, ..event };
        let mut interp = us_interpreter();
        interp.feed(&on(1, press(KEY_LEFTSHIFT)));
        interp.feed(&on(2, press(KEY_LEFTSHIFT)));
        interp.feed(&on(2, release(KEY_LEFTSHIFT)));
        let chord = interp.feed(&on(1, press(KEY_C))).expect("chord emitted");
        assert_eq!(chord.mods, Modifiers::SHIFT);

        interp.feed(&on(1, release(KEY_LEFTSHIFT)));
        let chord = interp.feed(&on(1, press(KEY_C))).expect("chord emitted");
        assert_eq!(chord.mods, Modifiers::empty());
    }

    #[test]
    fn a_duplicate_press_is_not_counted_twice() {
        let mut interp = us_interpreter();
        interp.feed(&press(KEY_LEFTCTRL));
        interp.feed(&press(KEY_LEFTCTRL));
        interp.feed(&release(KEY_LEFTCTRL));
        let chord = interp.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.mods, Modifiers::empty());
    }
}
