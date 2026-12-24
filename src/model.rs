use bitflags::bitflags;

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct Modifiers: u8 {
        const CTRL = 1 << 0;
        const ALT = 1 << 1;
        const SHIFT = 1 << 2;
        const SUPER = 1 << 3;
        const ALTGR = 1 << 4;
    }
}

impl Modifiers {
    pub const SHORTCUT: Self = Self::CTRL.union(Self::ALT).union(Self::SUPER);

    /// Tells shortcuts apart from typing.
    ///
    /// # Returns
    /// `true` when Ctrl, Alt or Super is held. Shift and `AltGr` alone only
    /// select a character.
    pub const fn is_shortcut(self) -> bool {
        self.intersects(Self::SHORTCUT)
    }

    pub fn names(self) -> Vec<&'static str> {
        [
            (Self::CTRL, "Ctrl"),
            (Self::ALT, "Alt"),
            (Self::ALTGR, "AltGr"),
            (Self::SHIFT, "Shift"),
            (Self::SUPER, "Super"),
        ]
        .into_iter()
        .filter(|(modifier, _)| self.contains(*modifier))
        .map(|(_, name)| name)
        .collect()
    }

    /// Builds the name of a key combination.
    ///
    /// # Arguments
    /// * `key_name` - Name of the key pressed while these modifiers were held.
    ///
    /// # Returns
    /// The modifiers and the key joined by `+`, such as `Ctrl+Shift+k`, or only
    /// the key name when no modifier is held.
    pub fn join_with(self, key_name: &str) -> String {
        let mut parts = self.names();
        parts.push(key_name);
        parts.join("+")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Chord {
    pub modifiers: Modifiers,
    pub key_code: u16,
    pub keysym_name: String,
}

impl Chord {
    pub fn new(modifiers: Modifiers, key_code: u16, keysym_name: impl Into<String>) -> Self {
        Self {
            modifiers,
            key_code,
            keysym_name: keysym_name.into(),
        }
    }

    /// Names the chord by its xkb keysym, which is unique per key.
    ///
    /// # Returns
    /// A name such as `Ctrl+bracketleft`.
    pub fn canonical_name(&self) -> String {
        self.modifiers.join_with(&self.keysym_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_name_orders_modifiers() {
        let chord = Chord::new(Modifiers::SHIFT | Modifiers::CTRL, 37, "k");
        assert_eq!(chord.canonical_name(), "Ctrl+Shift+k");
    }

    #[test]
    fn shift_and_altgr_alone_are_typing() {
        assert!(!Modifiers::empty().is_shortcut());
        assert!(!(Modifiers::SHIFT | Modifiers::ALTGR).is_shortcut());
        assert!((Modifiers::SHIFT | Modifiers::CTRL).is_shortcut());
        assert!(Modifiers::SUPER.is_shortcut());
    }

    #[test]
    fn canonical_name_without_modifiers_is_the_keysym() {
        let chord = Chord::new(Modifiers::empty(), 28, "Return");
        assert_eq!(chord.canonical_name(), "Return");
    }
}
