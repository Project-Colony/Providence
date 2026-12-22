//! What the user chose in Preferences about the window, and where it is kept.
//! What to copy is in [`crate::engine::settings`].

use crate::NAME;
use crate::engine::files;
use crate::i18n::{self, Locale};
use colony_ui::paths;
use colony_ui::preferences::StandardPreferences;
use serde::{Deserialize, Deserializer, Serialize};
use std::path::{Path, PathBuf};

/// The theme of a new installation: EVE, green ink on white ceramic.
const THEME: (&str, &str) = ("stellar_blade", "eve");

/// Everything Preferences can change. The Colony keys sit at the top level of
/// the file, under the names every Colony program writes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    #[serde(flatten)]
    pub standard: StandardPreferences,
    #[serde(default, deserialize_with = "lenient_language")]
    pub language: Language,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            standard: StandardPreferences {
                selected_theme: THEME.0.to_string(),
                selected_variant: THEME.1.to_string(),
                ..StandardPreferences::default()
            },
            language: Language::default(),
        }
    }
}

impl Prefs {
    /// Puts every preference into effect: theme, accent, both text sizes,
    /// fonts, motion, then the language.
    pub fn apply(&self) {
        self.standard.apply();
        i18n::set_locale(self.language.locale());
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// The system's language, read at each launch.
    #[default]
    Auto,
    En,
    Fr,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::Auto, Self::En, Self::Fr];

    pub fn locale(self) -> Locale {
        match self {
            Self::Auto => i18n::system_locale(),
            Self::En => Locale::En,
            Self::Fr => Locale::Fr,
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Auto => "preferences_language_auto",
            Self::En => "preferences_language_en",
            Self::Fr => "preferences_language_fr",
        }
    }
}

/// A language this build does not know, or a value of the wrong type, falls
/// back to Automatic instead of discarding the whole file, as the Colony keys
/// next to it do.
fn lenient_language<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Language, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// `<config>/Colony/<Program>/preferences/preferences.json`, found without
/// creating anything. `None` on a system with no configuration folder.
pub fn file_path() -> Option<PathBuf> {
    paths::locate::config_dir(NAME)
        .ok()
        .map(|dir| dir.join("preferences").join("preferences.json"))
}

/// The preferences saved at `path`. A file that cannot be read is an error for
/// the caller to report; the file itself is left alone until the user changes
/// something.
pub fn load(path: &Path) -> Result<Prefs, String> {
    files::load(path).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use colony_ui::{FontSize, TextSize};
    use std::fs;

    fn custom() -> Prefs {
        let mut prefs = Prefs {
            language: Language::Fr,
            ..Prefs::default()
        };
        prefs.standard.selected_theme = "nord".to_string();
        prefs.standard.selected_variant = "dark".to_string();
        prefs.standard.selected_accent = Some("violet".to_string());
        prefs.standard.font_size = FontSize::Large;
        prefs.standard.text_size_a11y = TextSize::XLarge;
        prefs.standard.dyslexia_font = true;
        prefs
    }

    #[test]
    fn preferences_round_trip_and_leave_no_temporary_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("preferences").join("preferences.json");

        assert_eq!(load(&path), Ok(Prefs::default()), "no file is the defaults");
        files::save(&path, &Prefs::default()).unwrap();
        files::save(&path, &custom()).unwrap();

        assert_eq!(load(&path), Ok(custom()));
        let files: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(files, ["preferences.json"]);
    }

    #[test]
    fn a_corrupt_file_is_an_error_and_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("preferences.json");
        fs::write(&path, "{ not json").unwrap();

        assert!(load(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ not json");
    }

    #[test]
    fn a_bad_value_falls_back_and_keeps_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("preferences.json");
        fs::write(
            &path,
            r#"{"language": 42, "selected_theme": "nord", "font_size": "huge", "unknown": true}"#,
        )
        .unwrap();

        let prefs = load(&path).unwrap();

        assert_eq!(prefs.language, Language::Auto);
        assert_eq!(prefs.standard.selected_theme, "nord");
        assert_eq!(prefs.standard.font_size, FontSize::Default);
    }

    #[test]
    fn files_sit_in_the_colony_layout() {
        let program = Path::new("Colony").join(NAME);
        let log = concat!(env!("CARGO_PKG_NAME"), ".log");

        assert!(
            file_path()
                .unwrap()
                .ends_with(program.join("preferences").join("preferences.json"))
        );
        assert!(
            crate::logging::file_path()
                .unwrap()
                .ends_with(program.join(log))
        );
    }
}
