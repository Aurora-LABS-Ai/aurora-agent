//! The virtual phones set up on this machine (Android Virtual Devices).
//!
//! Read from their `.ini` files, the same files the emulator reads, so
//! listing them is a directory read: nothing starts, nothing is asked of
//! `emulator -list-avds` (which takes a second and needs the emulator
//! installed to answer at all).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// One virtual device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvdInfo {
    /// The name the emulator is started with (`-avd <name>`).
    pub name: String,
    /// What Android Studio shows (`avd.ini.displayname`), else the name.
    pub display_name: String,
    /// `phone`, `tv`, `wear`, `auto`, `xr` or `tablet`.
    pub kind: String,
    /// Screen size in device pixels, when the config says.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub density: Option<u32>,
    /// `android-36` and the like.
    pub target: Option<String>,
    pub abi: Option<String>,
    /// Its config could be read, so the emulator can be asked to start it.
    pub runnable: bool,
}

/// Where AVDs live, by the emulator's own rules: `ANDROID_AVD_HOME`, then
/// `ANDROID_USER_HOME/avd`, `ANDROID_EMULATOR_HOME/avd`,
/// `ANDROID_SDK_HOME/.android/avd`, then `~/.android/avd`.
#[must_use]
pub fn avd_home() -> Option<PathBuf> {
    let env_dir = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty());
    env_dir("ANDROID_AVD_HOME")
        .or_else(|| env_dir("ANDROID_USER_HOME").map(|d| d.join("avd")))
        .or_else(|| env_dir("ANDROID_EMULATOR_HOME").map(|d| d.join("avd")))
        .or_else(|| env_dir("ANDROID_SDK_HOME").map(|d| d.join(".android").join("avd")))
        .or_else(|| dirs::home_dir().map(|d| d.join(".android").join("avd")))
}

/// Every AVD on this machine, sorted by name.
#[must_use]
pub fn list() -> Vec<AvdInfo> {
    avd_home().as_deref().map(list_in).unwrap_or_default()
}

/// [`list`] in one folder: the testable core.
#[must_use]
pub fn list_in(home: &Path) -> Vec<AvdInfo> {
    let Ok(entries) = std::fs::read_dir(home) else {
        return Vec::new();
    };
    let mut found: Vec<AvdInfo> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ini")))
        .filter_map(|ini| read_avd(home, &ini))
        .collect();
    found.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    found
}

fn read_avd(home: &Path, ini: &Path) -> Option<AvdInfo> {
    let name = ini.file_stem()?.to_string_lossy().to_string();
    let pointer = parse_ini(&std::fs::read_to_string(ini).ok()?);
    // `path=` is absolute; `path.rel=` is relative to the AVD home. Either can
    // be stale after the folder moved, so both are tried, then the plain
    // `<name>.avd` beside the `.ini`.
    let candidates = [
        pointer.get("path").map(PathBuf::from),
        pointer.get("path.rel").map(|rel| home.join(rel)),
        Some(home.join(format!("{name}.avd"))),
    ];
    let dir = candidates.into_iter().flatten().find(|dir| dir.join("config.ini").is_file());
    let config = dir
        .as_ref()
        .and_then(|dir| std::fs::read_to_string(dir.join("config.ini")).ok())
        .map(|text| parse_ini(&text))
        .unwrap_or_default();
    let number = |key: &str| config.get(key).and_then(|v| v.trim().parse::<u32>().ok());
    Some(AvdInfo {
        display_name: config
            .get("avd.ini.displayname")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| name.clone()),
        kind: kind_of(&config),
        width: number("hw.lcd.width"),
        height: number("hw.lcd.height"),
        density: number("hw.lcd.density"),
        target: pointer.get("target").cloned().or_else(|| config.get("image.sysdir.1").and_then(|s| api_of(s))),
        abi: config.get("abi.type").cloned(),
        runnable: dir.is_some(),
        name,
    })
}

/// `system-images/android-36/google_apis/x86_64/` → `android-36`.
fn api_of(sysdir: &str) -> Option<String> {
    sysdir
        .split(['/', '\\'])
        .find(|part| part.starts_with("android-"))
        .map(str::to_string)
}

fn kind_of(config: &HashMap<String, String>) -> String {
    let tag = config.get("tag.id").map(|s| s.to_lowercase()).unwrap_or_default();
    let device = config.get("hw.device.name").map(|s| s.to_lowercase()).unwrap_or_default();
    let kind = if tag.contains("tv") {
        "tv"
    } else if tag.contains("wear") {
        "wear"
    } else if tag.contains("automotive") {
        "auto"
    } else if tag.contains("xr") {
        "xr"
    } else if device.contains("tablet") {
        "tablet"
    } else {
        "phone"
    };
    kind.to_string()
}

/// `key=value` lines; blank lines and `#` comments skipped. Keys keep their
/// case; the emulator's are lower-case already.
#[must_use]
pub fn parse_ini(text: &str) -> HashMap<String, String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_string(), value.trim().to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn avd(home: &Path, name: &str, config: &str) {
        let dir = home.join(format!("{name}.avd"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.ini"), config).unwrap();
        std::fs::write(
            home.join(format!("{name}.ini")),
            format!("avd.ini.encoding=UTF-8\npath={}\ntarget=android-36\n", dir.display()),
        )
        .unwrap();
    }

    #[test]
    fn reads_name_size_and_kind_from_the_files_the_emulator_reads() {
        let home = tempfile::tempdir().unwrap();
        avd(
            home.path(),
            "Pixel9_API36",
            "avd.ini.displayname=Pixel 9 API 36\nhw.lcd.width=1080\nhw.lcd.height=2424\nhw.lcd.density=420\ntag.id=google_apis_playstore\nabi.type=x86_64\n",
        );
        avd(home.path(), "Android_TV_36", "tag.id=android-tv\nhw.lcd.width=1920\nhw.lcd.height=1080\n");
        let found = list_in(home.path());
        assert_eq!(found.len(), 2);
        let tv = &found[0];
        assert_eq!((tv.name.as_str(), tv.kind.as_str()), ("Android_TV_36", "tv"));
        let pixel = &found[1];
        assert_eq!(pixel.display_name, "Pixel 9 API 36");
        assert_eq!((pixel.width, pixel.height, pixel.density), (Some(1080), Some(2424), Some(420)));
        assert_eq!(pixel.kind, "phone");
        assert_eq!(pixel.target.as_deref(), Some("android-36"));
        assert!(pixel.runnable);
    }

    #[test]
    fn a_moved_avd_is_found_beside_its_ini_and_a_broken_one_is_listed_not_runnable() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("Moved.avd");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.ini"), "hw.lcd.width=720\n").unwrap();
        std::fs::write(home.path().join("Moved.ini"), "path=Z:\\gone\\Moved.avd\n").unwrap();
        std::fs::write(home.path().join("Broken.ini"), "path=Z:\\gone\\Broken.avd\n").unwrap();
        let found = list_in(home.path());
        let moved = found.iter().find(|a| a.name == "Moved").unwrap();
        assert!(moved.runnable);
        assert_eq!(moved.width, Some(720));
        let broken = found.iter().find(|a| a.name == "Broken").unwrap();
        assert!(!broken.runnable);
    }

    #[test]
    fn a_missing_home_is_no_phones() {
        assert!(list_in(Path::new("/definitely/not/here")).is_empty());
    }
}
