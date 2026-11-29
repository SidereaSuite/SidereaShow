//! The settings of the window, kept as `settings.json` in the app config folder.
//!
//! This is the only file the session ever writes. A missing or broken file gives the defaults and is left alone until the next
//! save, so a hand-edited file with a typo is not destroyed by merely starting the app.

use std::io::{self, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const SETTINGS_FILE: &str = "settings.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Header keywords pinned as favourites (they show on top of the panel and in the info line).
    pub pinned: Vec<String>,
    pub panel_open: bool,
    /// Width of the side panel in CSS pixels; 0 is the default width of the design.
    pub panel_width: u32,
    pub filmstrip_open: bool,
    pub info_line: bool,
    /// Auto-stretch on or off; the choice carries from file to file and from one start to the next. Owned by the session (the
    /// window changes it with `set_auto_stretch`, not with `set_settings`).
    pub auto_stretch: bool,
    /// `system`, `dark` or `light`.
    pub theme: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            pinned: Vec::new(),
            panel_open: true,
            panel_width: 0,
            filmstrip_open: true,
            info_line: false,
            auto_stretch: true,
            theme: "system".to_owned(),
        }
    }
}

impl Settings {
    /// Reads `settings.json` from `dir`. Missing, unreadable or malformed gives the defaults; the file is not touched.
    pub fn load(dir: &Path) -> Settings {
        std::fs::read(dir.join(SETTINGS_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .map(migrate)
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default()
    }

    /// Writes `settings.json` to `dir` (created if missing): to a temporary file first, then renamed over the old one, so a crash
    /// or a full disk cannot leave half a file behind.
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        let temporary = dir.join(format!("{SETTINGS_FILE}.tmp"));
        let written = std::fs::File::create(&temporary).and_then(|mut file| {
            file.write_all(&json)?;
            file.sync_all()
        });
        match written.and_then(|()| std::fs::rename(&temporary, dir.join(SETTINGS_FILE))) {
            Ok(()) => Ok(()),
            Err(error) => {
                let _ = std::fs::remove_file(&temporary);
                Err(error)
            }
        }
    }
}

/// Files from before Auto became a switch hold `stretchMode` (`autoStf`, `linear`, ...): only `autoStf` means Auto was on. A file that
/// already has `autoStretch` is left alone.
fn migrate(mut value: serde_json::Value) -> serde_json::Value {
    if let Some(object) = value.as_object_mut() {
        let old = object.remove("stretchMode");
        if !object.contains_key("autoStretch")
            && let Some(mode) = old.as_ref().and_then(|m| m.as_str())
        {
            object.insert("autoStretch".to_owned(), (mode == "autoStf").into());
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let dir = TempDir::new();
        assert_eq!(Settings::load(&dir.0), Settings::default());
        assert_eq!(
            Settings::load(&dir.path("no-such-dir")),
            Settings::default()
        );
    }

    #[test]
    fn settings_survive_a_round_trip() {
        let dir = TempDir::new();
        let settings = Settings {
            pinned: vec!["OBJECT".into(), "EXPTIME".into()],
            panel_open: false,
            panel_width: 340,
            filmstrip_open: false,
            info_line: true,
            auto_stretch: false,
            theme: "dark".into(),
        };
        settings.save(&dir.0).unwrap();
        assert_eq!(Settings::load(&dir.0), settings);
    }

    #[test]
    fn save_creates_the_config_folder() {
        let dir = TempDir::new();
        let nested = dir.path("a").join("b");
        Settings::default().save(&nested).unwrap();
        assert!(nested.join(SETTINGS_FILE).is_file());
    }

    #[test]
    fn a_broken_file_gives_the_defaults_and_stays_untouched() {
        let dir = TempDir::new();
        let broken = b"{ \"panelOpen\": fa";
        let path = dir.write(SETTINGS_FILE, broken);
        assert_eq!(Settings::load(&dir.0), Settings::default());
        assert_eq!(std::fs::read(&path).unwrap(), broken);
    }

    #[test]
    fn a_field_of_the_wrong_type_counts_as_a_broken_file() {
        let dir = TempDir::new();
        dir.write(SETTINGS_FILE, br#"{"panelWidth": "wide"}"#);
        assert_eq!(Settings::load(&dir.0), Settings::default());
    }

    #[test]
    fn missing_and_unknown_fields_are_tolerated() {
        let dir = TempDir::new();
        dir.write(
            SETTINGS_FILE,
            br#"{"theme":"light","fromANewerVersion":[1,2]}"#,
        );
        let loaded = Settings::load(&dir.0);
        assert_eq!(loaded.theme, "light");
        assert!(loaded.panel_open);
        assert!(loaded.auto_stretch);
    }

    #[test]
    fn a_file_from_before_auto_stretch_keeps_its_choice() {
        let dir = TempDir::new();
        dir.write(
            SETTINGS_FILE,
            br#"{"theme":"light","stretchMode":"linear"}"#,
        );
        assert!(!Settings::load(&dir.0).auto_stretch);
        dir.write(SETTINGS_FILE, br#"{"stretchMode":"autoStf"}"#);
        assert!(Settings::load(&dir.0).auto_stretch);
        // The new field wins over the old one.
        dir.write(
            SETTINGS_FILE,
            br#"{"stretchMode":"linear","autoStretch":true}"#,
        );
        assert!(Settings::load(&dir.0).auto_stretch);
    }

    #[test]
    fn the_old_stretch_mode_is_not_written_again() {
        let dir = TempDir::new();
        dir.write(SETTINGS_FILE, br#"{"stretchMode":"log"}"#);
        let settings = Settings::load(&dir.0);
        assert!(!settings.auto_stretch);
        settings.save(&dir.0).unwrap();
        let text = std::fs::read_to_string(dir.path(SETTINGS_FILE)).unwrap();
        assert!(!text.contains("stretchMode"), "{text}");
        assert!(text.contains("\"autoStretch\": false"), "{text}");
    }

    #[test]
    fn saving_replaces_the_old_file_and_leaves_no_temporary_one() {
        let dir = TempDir::new();
        let mut settings = Settings::default();
        settings.save(&dir.0).unwrap();
        settings.theme = "dark".into();
        settings.save(&dir.0).unwrap();
        assert_eq!(Settings::load(&dir.0).theme, "dark");
        let names: Vec<_> = std::fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, [SETTINGS_FILE]);
    }

    #[test]
    fn a_failed_save_keeps_the_previous_file() {
        let dir = TempDir::new();
        let settings = Settings {
            theme: "dark".into(),
            ..Settings::default()
        };
        settings.save(&dir.0).unwrap();
        // A folder where the temporary file belongs makes the write fail before the rename.
        std::fs::create_dir(dir.path("settings.json.tmp")).unwrap();
        assert!(Settings::default().save(&dir.0).is_err());
        assert_eq!(Settings::load(&dir.0).theme, "dark");
    }

    #[test]
    fn the_file_is_camel_case_json() {
        let dir = TempDir::new();
        Settings::default().save(&dir.0).unwrap();
        let text = std::fs::read_to_string(dir.path(SETTINGS_FILE)).unwrap();
        assert!(text.contains("\"panelOpen\""), "{text}");
        assert!(text.contains("\"filmstripOpen\""), "{text}");
    }
}
