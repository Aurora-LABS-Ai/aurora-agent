//! The phone's own settings file, `<root>/phone.json`.
//!
//! The on/off switch is an app setting (`phoneTools`), because the window
//! needs it to build each turn's prompt. The rest is the engine's alone and
//! lives here: the Android SDK folder the user picked when Aurora could not
//! find one, and the phone to start when the agent does not name one.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PhoneConfig {
    /// The Android SDK folder. Empty: find it (`sdk::locate`).
    pub sdk_path: String,
    /// The virtual phone to start when none is named. Empty: the first one.
    pub default_phone: String,
}

impl PhoneConfig {
    /// The SDK folder the user set, when they set one.
    #[must_use]
    pub fn sdk_override(&self) -> Option<PathBuf> {
        let trimmed = self.sdk_path.trim();
        (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
    }
}

/// Where the file lives.
#[must_use]
pub fn file() -> PathBuf {
    crate::paths::config_dir().join("phone.json")
}

/// Read the settings. A missing file is the defaults; an unreadable one is
/// logged and treated as the defaults, so a damaged file never takes the
/// phone away.
#[must_use]
pub fn load() -> PhoneConfig {
    load_from(&file())
}

#[must_use]
pub fn load_from(path: &Path) -> PhoneConfig {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
            crate::logging::log_warn(
                "phone",
                &format!("{} is not valid ({error}); using the defaults", path.display()),
            );
            PhoneConfig::default()
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => PhoneConfig::default(),
        Err(error) => {
            crate::logging::log_warn("phone", &format!("could not read {}: {error}", path.display()));
            PhoneConfig::default()
        }
    }
}

/// Write the settings.
pub fn save(config: &PhoneConfig) -> Result<(), String> {
    save_to(&file(), config)
}

pub fn save_to(path: &Path, config: &PhoneConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("could not create {}: {e}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("could not write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_the_defaults_and_a_saved_one_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("phone.json");
        assert_eq!(load_from(&path), PhoneConfig::default());
        let config = PhoneConfig { sdk_path: r"D:\Android\Sdk".into(), default_phone: "Pixel_9".into() };
        save_to(&path, &config).unwrap();
        assert_eq!(load_from(&path), config);
    }

    #[test]
    fn a_damaged_file_does_not_take_the_phone_away() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("phone.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(load_from(&path), PhoneConfig::default());
    }

    #[test]
    fn a_blank_folder_means_find_it() {
        assert_eq!(PhoneConfig { sdk_path: "  ".into(), ..Default::default() }.sdk_override(), None);
        assert_eq!(
            PhoneConfig { sdk_path: " C:\\sdk ".into(), ..Default::default() }.sdk_override(),
            Some(PathBuf::from("C:\\sdk"))
        );
    }
}
