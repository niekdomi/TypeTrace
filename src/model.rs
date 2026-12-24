//! Layout-independent representation of keys, modifiers and chords.

use std::fmt;

use bitflags::bitflags;

bitflags! {
    /// Modifier keys that were effective when a chord completed.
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
    /// Modifier names in canonical display order.
    pub fn names(self) -> Vec<&'static str> {
        let mut out = Vec::new();
        for (flag, name) in [
            (Self::CTRL, "Ctrl"),
            (Self::ALT, "Alt"),
            (Self::ALTGR, "AltGr"),
            (Self::SHIFT, "Shift"),
            (Self::SUPER, "Super"),
        ] {
            if self.contains(flag) {
                out.push(name);
            }
        }
        out
    }
}

impl fmt::Display for Modifiers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.names().join("+"))
    }
}

/// A physical key, identified by its Linux evdev scancode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyId(pub u16);

/// A completed key combination: held modifiers plus the key that triggered it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Chord {
    pub mods: Modifiers,
    pub key: KeyId,
    pub symbol: String,
}

impl Chord {
    /// Builds a chord from its parts.
    pub fn new(mods: Modifiers, key: KeyId, symbol: impl Into<String>) -> Self {
        Self {
            mods,
            key,
            symbol: symbol.into(),
        }
    }

    /// Stable human-readable name such as `Ctrl+Shift+k`.
    pub fn canonical(&self) -> String {
        let mut parts = self.mods.names();
        parts.push(&self.symbol);
        parts.join("+")
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.canonical())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_orders_modifiers() {
        let chord = Chord::new(Modifiers::SHIFT | Modifiers::CTRL, KeyId(37), "k");
        assert_eq!(chord.canonical(), "Ctrl+Shift+k");
    }

    #[test]
    fn canonical_without_modifiers_is_the_symbol() {
        assert_eq!(
            Chord::new(Modifiers::empty(), KeyId(28), "Return").canonical(),
            "Return"
        );
    }
}
