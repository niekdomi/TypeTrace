use std::path::{Path, PathBuf};

use crate::config::CaptureConfig;

const SYSTEM_KEYBOARD_CONFIG: &str = "/etc/X11/xorg.conf.d/00-keyboard.conf";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleNames {
    pub rules: String,
    pub model: String,
    pub layout: String,
    pub variant: String,
    pub options: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Config,
    Environment,
    SystemConfig(PathBuf),
    Fallback,
}

impl Origin {
    pub fn describe(&self) -> String {
        match self {
            Self::Config => "typetrace config".to_string(),
            Self::Environment => "XKB_DEFAULT_* environment".to_string(),
            Self::SystemConfig(path) => path.display().to_string(),
            Self::Fallback => "libxkbcommon default (nothing detected)".to_string(),
        }
    }

    pub const fn is_detected(&self) -> bool {
        !matches!(self, Self::Fallback)
    }
}

#[derive(Debug, Clone)]
pub struct Detected {
    pub names: RuleNames,
    pub origin: Origin,
}

/// Finds the keyboard layout to interpret scancodes with.
///
/// # Arguments
/// * `config` - Capture settings, which take precedence over the
///   `XKB_DEFAULT_*` variables and the system keyboard configuration.
///
/// # Returns
/// The layout and where it was found. Empty names stand for the libxkbcommon
/// default.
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

fn detect() -> (RuleNames, Origin) {
    if let Some(names) = from_environment() {
        return (names, Origin::Environment);
    }
    if let Some(names) = from_system_config(Path::new(SYSTEM_KEYBOARD_CONFIG)) {
        return (
            names,
            Origin::SystemConfig(PathBuf::from(SYSTEM_KEYBOARD_CONFIG)),
        );
    }
    (RuleNames::default(), Origin::Fallback)
}

fn from_environment() -> Option<RuleNames> {
    let layout = environment_variable("XKB_DEFAULT_LAYOUT")?;
    Some(RuleNames {
        rules: environment_variable("XKB_DEFAULT_RULES").unwrap_or_default(),
        model: environment_variable("XKB_DEFAULT_MODEL").unwrap_or_default(),
        layout,
        variant: environment_variable("XKB_DEFAULT_VARIANT").unwrap_or_default(),
        options: environment_variable("XKB_DEFAULT_OPTIONS"),
    })
}

fn environment_variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn from_system_config(path: &Path) -> Option<RuleNames> {
    parse_keyboard_config(&std::fs::read_to_string(path).ok()?)
}

fn parse_keyboard_config(text: &str) -> Option<RuleNames> {
    Some(RuleNames {
        rules: String::new(),
        model: xkb_option(text, "XkbModel").unwrap_or_default(),
        layout: xkb_option(text, "XkbLayout")?,
        variant: xkb_option(text, "XkbVariant").unwrap_or_default(),
        options: xkb_option(text, "XkbOptions"),
    })
}

/// Reads one option from an X11 `InputClass` section.
///
/// # Arguments
/// * `text` - Contents of the X11 configuration file.
/// * `option_name` - Name of the option, such as `XkbLayout`.
///
/// # Returns
/// The value, or `None` when the option is missing, empty or commented out.
fn xkb_option(text: &str, option_name: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let mut quoted_words = line.split('"').skip(1).step_by(2);
        match quoted_words.next() {
            Some(name) if name == option_name => {}
            _ => continue,
        }
        return quoted_words
            .next()
            .map(str::to_string)
            .filter(|value| !value.is_empty());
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
    fn system_layout_and_variant_are_parsed() {
        let names = parse_keyboard_config(SAMPLE).expect("layout found");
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
        assert!(parse_keyboard_config("Section \"InputClass\"\nEndSection\n").is_none());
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
