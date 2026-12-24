//! Privacy filter deciding which chords may reach storage.

use crate::config::PrivacyConfig;
use crate::model::Chord;

/// Applies the configured recording rules to observed chords.
pub struct Filter {
    min_modifiers: u32,
    ignored_apps: Vec<String>,
}

impl Filter {
    /// Builds a filter from the privacy section of the config.
    pub fn new(config: &PrivacyConfig) -> Self {
        Self {
            min_modifiers: u32::from(config.min_modifiers),
            ignored_apps: config
                .ignored_apps
                .iter()
                .map(|a| a.to_lowercase())
                .collect(),
        }
    }

    /// Returns true when the chord may be counted for the given application.
    pub fn accepts(&self, chord: &Chord, app: Option<&str>) -> bool {
        chord.mods.bits().count_ones() >= self.min_modifiers && !self.app_is_ignored(app)
    }

    /// Returns true when the focused application is on the ignore list.
    fn app_is_ignored(&self, app: Option<&str>) -> bool {
        let Some(app) = app else { return false };
        let app = app.to_lowercase();
        self.ignored_apps
            .iter()
            .any(|ignored| app.contains(ignored))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{KeyId, Modifiers};

    fn chord(mods: Modifiers) -> Chord {
        Chord::new(mods, KeyId(46), "c")
    }

    fn filter(min_modifiers: u8) -> Filter {
        Filter::new(&PrivacyConfig {
            min_modifiers,
            ..PrivacyConfig::default()
        })
    }

    #[test]
    fn every_key_is_recorded_by_default() {
        let filter = Filter::new(&PrivacyConfig::default());
        assert!(filter.accepts(&chord(Modifiers::empty()), None));
        assert!(filter.accepts(&chord(Modifiers::CTRL), None));
    }

    #[test]
    fn one_modifier_minimum_drops_unmodified_keys() {
        let filter = filter(1);
        assert!(!filter.accepts(&chord(Modifiers::empty()), None));
        assert!(filter.accepts(&chord(Modifiers::CTRL), None));
    }

    #[test]
    fn higher_modifier_threshold_rejects_single_modifiers() {
        let filter = filter(2);
        assert!(!filter.accepts(&chord(Modifiers::CTRL), None));
        assert!(filter.accepts(&chord(Modifiers::CTRL | Modifiers::SHIFT), None));
    }

    #[test]
    fn ignored_apps_are_never_recorded() {
        let config = PrivacyConfig {
            ignored_apps: vec!["keepassxc".into()],
            ..PrivacyConfig::default()
        };
        let filter = Filter::new(&config);
        assert!(!filter.accepts(&chord(Modifiers::CTRL), Some("org.KeePassXC")));
        assert!(filter.accepts(&chord(Modifiers::CTRL), Some("firefox")));
    }
}
