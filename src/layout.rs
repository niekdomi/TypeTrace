//! Detection of the keyboard layout to interpret scancodes with.
//!
//! Nothing here maps individual keys: a layout is identified by its xkb
//! RMLVO names, which libxkbcommon compiles against the system's xkb data.

use std::path::{Path, PathBuf};

use crate::config::CaptureConfig;

/// Where systemd-localed stores the system-wide X11 keyboard configuration.
const LOCALED_CONF: &str = "/etc/X11/xorg.conf.d/00-keyboard.conf";

/// The xkb rules, model, layout, variant and options naming a keymap.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleNames {
    pub rules: String,
    pub model: String,
    pub layout: String,
    pub variant: String,
    pub options: Option<String>,
}

/// Where a layout was discovered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// Set explicitly in the typetrace config file.
    Config,
    /// Taken from the `XKB_DEFAULT_*` environment variables.
    Environment,
    /// Read from the system-wide keyboard configuration.
    Localed(PathBuf),
    /// Nothing was found; libxkbcommon's build default applies.
    Fallback,
}

impl Origin {
    /// Short description of the origin for diagnostics.
    pub fn describe(&self) -> String {
        match self {
            Self::Config => "typetrace config".to_string(),
            Self::Environment => "XKB_DEFAULT_* environment".to_string(),
            Self::Localed(path) => path.display().to_string(),
            Self::Fallback => "libxkbcommon default (nothing detected)".to_string(),
        }
    }

    /// Whether the layout was actually detected rather than guessed.
    pub const fn is_detected(&self) -> bool {
        !matches!(self, Self::Fallback)
    }
}

/// A resolved layout together with where it came from.
#[derive(Debug, Clone)]
pub struct Detected {
    pub names: RuleNames,
    pub origin: Origin,
}

/// Resolves the layout to use, preferring explicit configuration.
pub fn resolve(config: &CaptureConfig) -> Detected {
    let (mut names, mut origin) = detect();

    if let Some(layout) = &config.layout {
        names.layout.clone_from(layout);
        names.variant = config.variant.clone().unwrap_or_default();
        origin = Origin::Config;
    } else if let Some(variant) = &config.variant {
        names.variant.clone_from(variant);
    }
    if config.options.is_some() {
        names.options.clone_from(&config.options);
    }

    Detected { names, origin }
}

/// Finds a layout from the environment, then the system configuration.
fn detect() -> (RuleNames, Origin) {
    if let Some(names) = from_environment() {
        return (names, Origin::Environment);
    }
    if let Some(names) = from_localed(Path::new(LOCALED_CONF)) {
        return (names, Origin::Localed(PathBuf::from(LOCALED_CONF)));
    }
    (RuleNames::default(), Origin::Fallback)
}

/// Reads the layout from the `XKB_DEFAULT_*` environment variables.
fn from_environment() -> Option<RuleNames> {
    let layout = std::env::var("XKB_DEFAULT_LAYOUT")
        .ok()
        .filter(|v| !v.is_empty())?;
    Some(RuleNames {
        rules: env_or_default("XKB_DEFAULT_RULES"),
        model: env_or_default("XKB_DEFAULT_MODEL"),
        layout,
        variant: env_or_default("XKB_DEFAULT_VARIANT"),
        options: std::env::var("XKB_DEFAULT_OPTIONS")
            .ok()
            .filter(|v| !v.is_empty()),
    })
}

/// Reads an environment variable, treating unset and empty alike.
fn env_or_default(key: &str) -> String {
    std::env::var(key).unwrap_or_default()
}

/// Reads the layout from the system-wide keyboard configuration file.
fn from_localed(path: &Path) -> Option<RuleNames> {
    parse_localed(&std::fs::read_to_string(path).ok()?)
}

/// Extracts the `Xkb*` options from an X11 `InputClass` section.
fn parse_localed(text: &str) -> Option<RuleNames> {
    let names = RuleNames {
        rules: String::new(),
        model: xkb_option(text, "XkbModel").unwrap_or_default(),
        layout: xkb_option(text, "XkbLayout")?,
        variant: xkb_option(text, "XkbVariant").unwrap_or_default(),
        options: xkb_option(text, "XkbOptions").filter(|v| !v.is_empty()),
    };
    Some(names)
}

/// Returns the value of `Option "<name>" "<value>"` from an X11 config file.
fn xkb_option(text: &str, name: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let mut quoted = line.split('"').skip(1).step_by(2);
        match quoted.next() {
            Some(key) if key == name => {}
            _ => continue,
        }
        return quoted.next().map(str::to_string).filter(|v| !v.is_empty());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
# Read and parsed by systemd-localed. It's probably wise not to edit this file
Section "InputClass"
        Identifier "system-keyboard"
        MatchIsKeyboard "on"
        Option "XkbLayout" "ch"
        Option "XkbVariant" "de_nodeadkeys"
EndSection
"#;

    #[test]
    fn localed_layout_and_variant_are_parsed() {
        let names = parse_localed(SAMPLE).expect("layout found");
        assert_eq!(names.layout, "ch");
        assert_eq!(names.variant, "de_nodeadkeys");
        assert_eq!(names.options, None);
    }

    #[test]
    fn blank_lines_do_not_stop_the_search() {
        let text = "\n\nSection \"InputClass\"\n\n        Option \"XkbLayout\" \"ch\"\n";
        assert_eq!(xkb_option(text, "XkbLayout").as_deref(), Some("ch"));
    }

    #[test]
    fn a_file_without_a_layout_yields_nothing() {
        assert!(parse_localed("Section \"InputClass\"\nEndSection\n").is_none());
    }

    #[test]
    fn commented_options_are_ignored() {
        let text = "#        Option \"XkbLayout\" \"de\"\n        Option \"XkbLayout\" \"fr\"\n";
        assert_eq!(xkb_option(text, "XkbLayout").as_deref(), Some("fr"));
    }

    #[test]
    fn identifier_lines_are_not_mistaken_for_options() {
        assert_eq!(xkb_option(SAMPLE, "XkbModel"), None);
        assert_eq!(xkb_option(SAMPLE, "Identifier"), None);
    }

    #[test]
    fn config_layout_overrides_detection() {
        let config = CaptureConfig {
            layout: Some("dvorak".into()),
            ..CaptureConfig::default()
        };
        let detected = resolve(&config);
        assert_eq!(detected.names.layout, "dvorak");
        assert_eq!(detected.origin, Origin::Config);
    }

    #[test]
    fn config_options_apply_on_top_of_a_detected_layout() {
        let config = CaptureConfig {
            options: Some("ctrl:nocaps".into()),
            ..CaptureConfig::default()
        };
        let detected = resolve(&config);
        assert_eq!(detected.names.options.as_deref(), Some("ctrl:nocaps"));
    }
}
