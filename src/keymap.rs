use std::collections::HashSet;

use anyhow::{Context, Result};
use xkbcommon::xkb;

use crate::capture::{KeyAction, RawKeyEvent};
use crate::config::CaptureConfig;
use crate::layout::{self, Origin};
use crate::model::{Chord, Modifiers};

const EVDEV_TO_XKB_OFFSET: u32 = 8;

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

/// Shortens a keysym name to what is printed on a key cap.
///
/// # Arguments
/// * `keysym_name` - An xkb keysym name, such as `bracketleft` or `Return`.
///
/// # Returns
/// The character the key types, a common abbreviation, or the unchanged name
/// when neither exists.
pub fn key_label(keysym_name: &str) -> String {
    let abbreviation = match keysym_name {
        "Escape" => "Esc",
        "BackSpace" => "\u{232b}",
        "Return" | "KP_Enter" => "\u{23ce}",
        "Caps_Lock" => "Caps",
        "Shift_L" | "Shift_R" => "Shift",
        "Control_L" | "Control_R" => "Ctrl",
        "Alt_L" | "Alt_R" => "Alt",
        "Super_L" | "Super_R" => "Super",
        "ISO_Level3_Shift" => "AltGr",
        "Num_Lock" => "Num",
        "space" => "space",
        _ => {
            let keysym = xkb::keysym_from_name(keysym_name, xkb::KEYSYM_NO_FLAGS);
            let text = xkb::keysym_to_utf8(keysym);
            let text = text.trim_end_matches('\0');
            return if text.is_empty() || text.chars().any(char::is_control) {
                keysym_name.to_string()
            } else {
                text.to_string()
            };
        }
    };
    abbreviation.to_string()
}

pub fn chord_label(chord: &Chord) -> String {
    chord.modifiers.join_with(&key_label(&chord.keysym_name))
}

#[derive(Debug, Clone)]
pub struct Interpretation {
    pub keysym_name: String,
    pub unshifted_keysym_name: String,
    pub modifiers: Modifiers,
    pub chord: Option<Chord>,
    pub recovered_press: bool,
}

pub struct Interpreter {
    keymap: xkb::Keymap,
    state: xkb::State,
    origin: Origin,
    held_keys: HashSet<(u64, u16)>,
}

impl Interpreter {
    /// Prepares an interpreter for the user's keyboard layout.
    ///
    /// # Arguments
    /// * `config` - Capture settings; a layout named here overrides detection.
    ///
    /// # Returns
    /// An interpreter with no keys held, or an error when xkb does not know the
    /// layout.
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
            held_keys: HashSet::new(),
        })
    }

    pub fn layout_name(&self) -> String {
        match self.keymap.num_layouts() {
            0 => "unknown".to_string(),
            _ => self.keymap.layout_get_name(0).to_string(),
        }
    }

    pub const fn origin(&self) -> &Origin {
        &self.origin
    }

    /// Names a key as if no modifier were held.
    ///
    /// # Arguments
    /// * `key_code` - The key's Linux evdev scancode.
    ///
    /// # Returns
    /// The xkb keysym name, such as `bracketleft`.
    pub fn unshifted_keysym_name(&self, key_code: u16) -> String {
        let xkb_key = xkb_keycode(key_code);
        let layout = self.state.key_get_layout(xkb_key);
        let keysym = self
            .keymap
            .key_get_syms_by_level(xkb_key, layout, 0)
            .first()
            .copied()
            .unwrap_or_else(|| self.state.key_get_one_sym(xkb_key));
        xkb::keysym_get_name(keysym)
    }

    /// Applies one key event to the modifier state.
    ///
    /// # Arguments
    /// * `event` - The next event, in the order it was read.
    ///
    /// # Returns
    /// The chord completed by a key press, or `None` for releases and repeats.
    pub fn feed(&mut self, event: &RawKeyEvent) -> Option<Chord> {
        self.interpret(event).chord
    }

    /// Applies one key event like [`Interpreter::feed`], keeping the details.
    ///
    /// # Arguments
    /// * `event` - The next event, in the order it was read.
    ///
    /// # Returns
    /// The chord together with the state it was derived from.
    pub fn interpret(&mut self, event: &RawKeyEvent) -> Interpretation {
        let xkb_key = xkb_keycode(event.key_code);
        let keysym = self.state.key_get_one_sym(xkb_key);
        let unshifted_keysym_name = self.unshifted_keysym_name(event.key_code);
        let modifiers = self.active_modifiers();

        let mut chord = None;
        let mut recovered_press = false;
        match event.action {
            KeyAction::Press => {
                let chord_modifiers = if MODIFIER_KEYSYMS.contains(&keysym.raw()) {
                    Modifiers::empty()
                } else {
                    modifiers
                };
                chord = Some(Chord::new(
                    chord_modifiers,
                    event.key_code,
                    unshifted_keysym_name.clone(),
                ));
                self.hold_key(event.device_id, event.key_code);
            }
            KeyAction::Repeat => {
                recovered_press = self.hold_key(event.device_id, event.key_code);
            }
            KeyAction::Release => self.release_key(event.device_id, event.key_code),
        }

        Interpretation {
            keysym_name: xkb::keysym_get_name(keysym),
            unshifted_keysym_name,
            modifiers,
            chord,
            recovered_press,
        }
    }

    /// Marks a key as held on one keyboard.
    ///
    /// # Arguments
    /// * `device_id` - Keyboard the key belongs to.
    /// * `key_code` - The key's Linux evdev scancode.
    ///
    /// # Returns
    /// `true` when that keyboard was not already holding the key.
    fn hold_key(&mut self, device_id: u64, key_code: u16) -> bool {
        let held_before = self.is_held(key_code);
        let newly_held = self.held_keys.insert((device_id, key_code));
        if newly_held && !held_before {
            self.state
                .update_key(xkb_keycode(key_code), xkb::KeyDirection::Down);
        }
        newly_held
    }

    pub fn release_device(&mut self, device_id: u64) {
        let device_keys: Vec<u16> = self
            .held_keys
            .iter()
            .filter(|(holding_device_id, _)| *holding_device_id == device_id)
            .map(|&(_, key_code)| key_code)
            .collect();
        for key_code in device_keys {
            self.release_key(device_id, key_code);
        }
    }

    fn release_key(&mut self, device_id: u64, key_code: u16) {
        let was_held = self.held_keys.remove(&(device_id, key_code));
        if was_held && !self.is_held(key_code) {
            self.state
                .update_key(xkb_keycode(key_code), xkb::KeyDirection::Up);
        }
    }

    fn is_held(&self, key_code: u16) -> bool {
        self.held_keys
            .iter()
            .any(|&(_, held_key_code)| held_key_code == key_code)
    }

    fn active_modifiers(&self) -> Modifiers {
        [
            (xkb::MOD_NAME_CTRL, Modifiers::CTRL),
            (xkb::MOD_NAME_ALT, Modifiers::ALT),
            (xkb::MOD_NAME_SHIFT, Modifiers::SHIFT),
            (xkb::MOD_NAME_LOGO, Modifiers::SUPER),
            (xkb::MOD_NAME_ISO_LEVEL3_SHIFT, Modifiers::ALTGR),
        ]
        .into_iter()
        .filter(|(name, _)| {
            self.state
                .mod_name_is_active(name, xkb::STATE_MODS_EFFECTIVE)
        })
        .map(|(_, modifier)| modifier)
        .collect()
    }
}

fn xkb_keycode(key_code: u16) -> xkb::Keycode {
    xkb::Keycode::new(u32::from(key_code) + EVDEV_TO_XKB_OFFSET)
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;

    fn press(key_code: u16) -> RawKeyEvent {
        RawKeyEvent {
            device_id: 0,
            key_code,
            action: KeyAction::Press,
            pressed_at: SystemTime::now(),
        }
    }

    fn release(key_code: u16) -> RawKeyEvent {
        RawKeyEvent {
            device_id: 0,
            key_code,
            action: KeyAction::Release,
            pressed_at: SystemTime::now(),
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
        let mut interpreter = us_interpreter();
        let chord = interpreter
            .feed(&press(KEY_LEFTCTRL))
            .expect("modifier recorded");
        assert_eq!(chord.canonical_name(), "Control_L");
        assert_eq!(chord.modifiers, Modifiers::empty());
    }

    #[test]
    fn a_modifier_pressed_while_another_is_held_records_no_modifiers() {
        let mut interpreter = us_interpreter();
        interpreter.feed(&press(KEY_LEFTCTRL));
        let chord = interpreter
            .feed(&press(KEY_LEFTSHIFT))
            .expect("modifier recorded");
        assert_eq!(chord.modifiers, Modifiers::empty());
    }

    #[test]
    fn shift_and_the_key_it_modifies_are_separate_rows() {
        let mut interpreter = us_interpreter();
        let shift = interpreter
            .feed(&press(KEY_LEFTSHIFT))
            .expect("shift recorded");
        let letter = interpreter.feed(&press(KEY_C)).expect("letter recorded");
        assert_eq!(shift.canonical_name(), "Shift_L");
        assert_eq!(letter.canonical_name(), "Shift+c");
        assert_eq!(letter.key_code, KEY_C);
    }

    #[test]
    fn held_modifier_is_reflected_in_the_chord() {
        let mut interpreter = us_interpreter();
        interpreter.feed(&press(KEY_LEFTCTRL));
        let chord = interpreter.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.modifiers, Modifiers::CTRL);
        assert_eq!(chord.canonical_name(), "Ctrl+c");
    }

    #[test]
    fn releasing_a_modifier_clears_it() {
        let mut interpreter = us_interpreter();
        interpreter.feed(&press(KEY_LEFTCTRL));
        interpreter.feed(&release(KEY_LEFTCTRL));
        let chord = interpreter.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.modifiers, Modifiers::empty());
    }

    #[test]
    fn shift_does_not_change_the_symbol() {
        let mut interpreter = us_interpreter();
        interpreter.feed(&press(KEY_LEFTCTRL));
        interpreter.feed(&press(KEY_LEFTSHIFT));
        let chord = interpreter.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.canonical_name(), "Ctrl+Shift+c");
    }

    #[test]
    fn the_same_scancode_resolves_differently_per_layout() {
        const KEY_Y: u16 = 21;

        let mut us_layout = interpreter_for("us", None);
        us_layout.feed(&press(KEY_LEFTCTRL));
        let chord = us_layout.feed(&press(KEY_Y)).expect("chord emitted");
        assert_eq!(chord.canonical_name(), "Ctrl+y");
        assert_eq!(chord.key_code, KEY_Y);

        let mut swiss_layout = interpreter_for("ch", Some("de_nodeadkeys"));
        swiss_layout.feed(&press(KEY_LEFTCTRL));
        let chord = swiss_layout.feed(&press(KEY_Y)).expect("chord emitted");
        assert_eq!(chord.canonical_name(), "Ctrl+z");
        assert_eq!(chord.key_code, KEY_Y);
    }

    #[test]
    fn repeats_never_produce_a_chord() {
        let mut interpreter = us_interpreter();
        let repeat = RawKeyEvent {
            action: KeyAction::Repeat,
            ..press(KEY_C)
        };
        assert!(interpreter.feed(&repeat).is_none());
    }

    fn repeat_of(key_code: u16) -> RawKeyEvent {
        RawKeyEvent {
            action: KeyAction::Repeat,
            ..press(key_code)
        }
    }

    #[test]
    fn an_unmatched_release_cannot_leave_a_modifier_stuck() {
        let mut interpreter = us_interpreter();
        interpreter.feed(&release(KEY_LEFTCTRL));
        interpreter.feed(&release(KEY_LEFTCTRL));
        let chord = interpreter.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.modifiers, Modifiers::empty());
    }

    #[test]
    fn a_repeat_recovers_a_modifier_whose_press_was_missed() {
        let mut interpreter = us_interpreter();
        let seen = interpreter.interpret(&repeat_of(KEY_LEFTSHIFT));
        assert!(seen.recovered_press);

        let chord = interpreter.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.modifiers, Modifiers::SHIFT);
    }

    #[test]
    fn a_recovered_modifier_still_releases_normally() {
        let mut interpreter = us_interpreter();
        interpreter.feed(&repeat_of(KEY_LEFTSHIFT));
        interpreter.feed(&release(KEY_LEFTSHIFT));
        let chord = interpreter.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.modifiers, Modifiers::empty());
    }

    #[test]
    fn a_modifier_stays_held_while_another_keyboard_holds_it() {
        let on = |device_id, event: RawKeyEvent| RawKeyEvent { device_id, ..event };
        let mut interpreter = us_interpreter();
        interpreter.feed(&on(1, press(KEY_LEFTSHIFT)));
        interpreter.feed(&on(2, press(KEY_LEFTSHIFT)));
        interpreter.feed(&on(2, release(KEY_LEFTSHIFT)));
        let chord = interpreter
            .feed(&on(1, press(KEY_C)))
            .expect("chord emitted");
        assert_eq!(chord.modifiers, Modifiers::SHIFT);

        interpreter.feed(&on(1, release(KEY_LEFTSHIFT)));
        let chord = interpreter
            .feed(&on(1, press(KEY_C)))
            .expect("chord emitted");
        assert_eq!(chord.modifiers, Modifiers::empty());
    }

    #[test]
    fn detaching_a_keyboard_releases_only_its_own_keys() {
        let mut interpreter = us_interpreter();
        interpreter.feed(&RawKeyEvent {
            device_id: 1,
            ..press(KEY_LEFTCTRL)
        });
        interpreter.feed(&RawKeyEvent {
            device_id: 2,
            ..press(KEY_LEFTSHIFT)
        });
        interpreter.release_device(1);
        let chord = interpreter.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.modifiers, Modifiers::SHIFT);
    }

    #[test]
    fn a_duplicate_press_is_not_counted_twice() {
        let mut interpreter = us_interpreter();
        interpreter.feed(&press(KEY_LEFTCTRL));
        interpreter.feed(&press(KEY_LEFTCTRL));
        interpreter.feed(&release(KEY_LEFTCTRL));
        let chord = interpreter.feed(&press(KEY_C)).expect("chord emitted");
        assert_eq!(chord.modifiers, Modifiers::empty());
    }

    #[test]
    fn labels_show_what_a_key_types() {
        assert_eq!(key_label("bracketleft"), "[");
        assert_eq!(key_label("Control_L"), "Ctrl");
        assert_eq!(key_label("F5"), "F5");
        let chord = Chord::new(Modifiers::CTRL, 26, "bracketleft");
        assert_eq!(chord_label(&chord), "Ctrl+[");
    }
}
