//! Where the Android tools are on this machine, and what is missing.
//!
//! Nothing here assumes the developer's own PC. The SDK can be anywhere, so it
//! is looked for in the order a person would expect to be obeyed:
//!
//! 1. the folder chosen in Settings (`phone.json`, `sdkPath`),
//! 2. `ANDROID_HOME`, then the older `ANDROID_SDK_ROOT`,
//! 3. where Android Studio installs it on this platform,
//! 4. the SDK an `adb` on the PATH belongs to.
//!
//! The answer is a [`SetupReport`]: every piece found, with its path, and
//! every piece missing, with what it is for and how to get it. The settings
//! page shows that report as it is; the agent's tools refuse with its first
//! missing item, so the model can tell the user exactly what to install.

use std::path::{Path, PathBuf};

use serde::Serialize;

use super::avd::{self, AvdInfo};

/// Where the SDK was found, for the settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SdkSource {
    /// The folder the user chose in Settings.
    Setting,
    AndroidHome,
    AndroidSdkRoot,
    /// Android Studio's default install folder for this platform.
    DefaultFolder,
    /// The SDK an `adb` on the PATH sits in.
    AdbOnPath,
}

/// The Android SDK Aurora will use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sdk {
    pub root: PathBuf,
    pub source: SdkSource,
}

impl Sdk {
    /// `platform-tools/adb`, when installed.
    #[must_use]
    pub fn adb(&self) -> Option<PathBuf> {
        existing(self.root.join("platform-tools").join(exe("adb")))
    }

    /// `emulator/emulator`, when installed.
    #[must_use]
    pub fn emulator(&self) -> Option<PathBuf> {
        existing(self.root.join("emulator").join(exe("emulator")))
    }

    /// `sdkmanager` from the command-line tools, when installed. Newest
    /// layout first (`cmdline-tools/latest`), then any versioned folder, then
    /// the long-deprecated `tools/bin`.
    #[must_use]
    pub fn sdkmanager(&self) -> Option<PathBuf> {
        self.cmdline_tool("sdkmanager")
    }

    /// `avdmanager`, found like [`Self::sdkmanager`].
    #[must_use]
    pub fn avdmanager(&self) -> Option<PathBuf> {
        self.cmdline_tool("avdmanager")
    }

    fn cmdline_tool(&self, name: &str) -> Option<PathBuf> {
        let file = script(name);
        let cmdline = self.root.join("cmdline-tools");
        if let Some(found) = existing(cmdline.join("latest").join("bin").join(&file)) {
            return Some(found);
        }
        if let Ok(entries) = std::fs::read_dir(&cmdline) {
            let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
            dirs.sort();
            for dir in dirs.into_iter().rev() {
                if let Some(found) = existing(dir.join("bin").join(&file)) {
                    return Some(found);
                }
            }
        }
        existing(self.root.join("tools").join("bin").join(&file))
    }

    /// Installed system images, as `sdkmanager` names them
    /// (`system-images;android-36;google_apis;x86_64`).
    #[must_use]
    pub fn system_images(&self) -> Vec<String> {
        let mut found = Vec::new();
        let base = self.root.join("system-images");
        for api in subdirs(&base) {
            for tag in subdirs(&api) {
                for abi in subdirs(&tag) {
                    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    found.push(format!("system-images;{};{};{}", name(&api), name(&tag), name(&abi)));
                }
            }
        }
        found.sort();
        found
    }
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default();
    dirs.sort();
    dirs
}

fn existing(path: PathBuf) -> Option<PathBuf> {
    path.is_file().then_some(path)
}

/// `name` with this platform's program suffix.
fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// The command-line tools are batch files on Windows and shell scripts
/// elsewhere.
fn script(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.bat")
    } else {
        name.to_string()
    }
}

/// Is `root` an Android SDK at all? Any one of its tool folders will do: a
/// fresh Android Studio install can have the emulator before platform-tools.
#[must_use]
pub fn looks_like_sdk(root: &Path) -> bool {
    ["platform-tools", "emulator", "cmdline-tools", "system-images", "platforms"]
        .iter()
        .any(|dir| root.join(dir).is_dir())
}

/// Android Studio's default SDK folder on this platform.
#[must_use]
pub fn default_folder() -> Option<PathBuf> {
    if cfg!(windows) {
        dirs::data_local_dir().map(|d| d.join("Android").join("Sdk"))
    } else if cfg!(target_os = "macos") {
        dirs::home_dir().map(|d| d.join("Library").join("Android").join("sdk"))
    } else {
        dirs::home_dir().map(|d| d.join("Android").join("Sdk"))
    }
}

/// What the lookup reads, gathered in one place so a test can supply it.
#[derive(Debug, Clone, Default)]
pub struct LookupInputs {
    pub setting: Option<PathBuf>,
    pub android_home: Option<PathBuf>,
    pub android_sdk_root: Option<PathBuf>,
    pub default_folder: Option<PathBuf>,
    pub path_dirs: Vec<PathBuf>,
}

impl LookupInputs {
    /// This machine, now.
    #[must_use]
    pub fn from_machine() -> Self {
        let env_dir = |name: &str| {
            std::env::var_os(name).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty())
        };
        Self {
            setting: super::config::load().sdk_override(),
            android_home: env_dir("ANDROID_HOME"),
            android_sdk_root: env_dir("ANDROID_SDK_ROOT"),
            default_folder: default_folder(),
            path_dirs: std::env::split_paths(&crate::shell::env::effective_path()).collect(),
        }
    }
}

/// The outcome of a lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    Found(Sdk),
    /// The folder chosen in Settings is not an SDK. Reported rather than
    /// skipped: the user asked for that folder, and quietly using another
    /// would hide the mistake.
    SettingIsNotAnSdk(PathBuf),
    NotFound,
}

/// Find the SDK, in the order the module comment gives.
#[must_use]
pub fn lookup(inputs: &LookupInputs) -> Lookup {
    if let Some(chosen) = &inputs.setting {
        return if looks_like_sdk(chosen) {
            Lookup::Found(Sdk { root: chosen.clone(), source: SdkSource::Setting })
        } else {
            Lookup::SettingIsNotAnSdk(chosen.clone())
        };
    }
    let candidates = [
        (&inputs.android_home, SdkSource::AndroidHome),
        (&inputs.android_sdk_root, SdkSource::AndroidSdkRoot),
        (&inputs.default_folder, SdkSource::DefaultFolder),
    ];
    for (dir, source) in candidates {
        if let Some(dir) = dir {
            if looks_like_sdk(dir) {
                return Lookup::Found(Sdk { root: dir.clone(), source });
            }
        }
    }
    // `…/platform-tools/adb` → the SDK is two folders up.
    for dir in &inputs.path_dirs {
        if dir.join(exe("adb")).is_file() && dir.file_name().is_some_and(|n| n == "platform-tools") {
            if let Some(root) = dir.parent() {
                return Lookup::Found(Sdk { root: root.to_path_buf(), source: SdkSource::AdbOnPath });
            }
        }
    }
    Lookup::NotFound
}

/// The SDK on this machine, or the reason there is none, as one sentence.
pub fn locate() -> Result<Sdk, String> {
    match lookup(&LookupInputs::from_machine()) {
        Lookup::Found(sdk) => Ok(sdk),
        Lookup::SettingIsNotAnSdk(path) => Err(format!(
            "The Android SDK folder set in Settings → Agent → Phone control ({}) is not an Android SDK. \
             Ask the user to pick the folder that contains `platform-tools` and `emulator`, or clear the setting so Aurora looks for it.",
            path.display()
        )),
        Lookup::NotFound => Err(
            "No Android SDK was found on this machine. Ask the user to install Android Studio (it installs the SDK), \
             or to set the SDK folder in Settings → Agent → Phone control."
                .into(),
        ),
    }
}

/// One thing the phone needs that this machine does not have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Missing {
    /// `sdk`, `adb`, `emulator` or `phone`. Stable, for the settings page.
    pub id: &'static str,
    /// What is missing, in a few words.
    pub title: String,
    /// How to get it.
    pub fix: String,
    /// The `sdkmanager` package that installs it, when there is one.
    pub package: Option<String>,
}

/// Everything the settings page needs to say whether the phone can work here.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupReport {
    /// Nothing is missing: a phone can be started.
    pub ready: bool,
    pub sdk_root: Option<String>,
    pub sdk_source: Option<SdkSource>,
    pub adb: Option<String>,
    pub emulator: Option<String>,
    pub sdkmanager: Option<String>,
    pub avdmanager: Option<String>,
    /// The folder Android Studio would use here, for the "install" advice.
    pub default_folder: Option<String>,
    pub phones: Vec<AvdInfo>,
    pub system_images: Vec<String>,
    pub missing: Vec<Missing>,
}

/// Read this machine and report.
#[must_use]
pub fn setup_report() -> SetupReport {
    report_for(&LookupInputs::from_machine(), &avd::avd_home())
}

/// [`setup_report`] over given inputs: the testable core.
#[must_use]
pub fn report_for(inputs: &LookupInputs, avd_home: &Option<PathBuf>) -> SetupReport {
    let shown = |p: &Path| p.display().to_string();
    let default_folder = inputs.default_folder.as_deref().map(shown);
    let mut report = SetupReport {
        ready: false,
        sdk_root: None,
        sdk_source: None,
        adb: None,
        emulator: None,
        sdkmanager: None,
        avdmanager: None,
        default_folder: default_folder.clone(),
        phones: avd_home.as_deref().map(avd::list_in).unwrap_or_default(),
        system_images: Vec::new(),
        missing: Vec::new(),
    };
    let sdk = match lookup(inputs) {
        Lookup::Found(sdk) => sdk,
        Lookup::SettingIsNotAnSdk(path) => {
            report.missing.push(Missing {
                id: "sdk",
                title: "The chosen folder is not an Android SDK".into(),
                fix: format!(
                    "{} has no platform-tools or emulator folder. Choose the folder that contains them, or clear the setting so Aurora looks for the SDK itself.",
                    path.display()
                ),
                package: None,
            });
            return report;
        }
        Lookup::NotFound => {
            report.missing.push(Missing {
                id: "sdk",
                title: "No Android SDK on this computer".into(),
                fix: format!(
                    "Install Android Studio from developer.android.com/studio; it installs the SDK{}. If the SDK is already somewhere else, choose its folder here.",
                    default_folder.as_deref().map(|f| format!(" in {f}")).unwrap_or_default()
                ),
                package: None,
            });
            return report;
        }
    };
    report.sdk_root = Some(shown(&sdk.root));
    report.sdk_source = Some(sdk.source);
    report.adb = sdk.adb().as_deref().map(shown);
    report.emulator = sdk.emulator().as_deref().map(shown);
    report.sdkmanager = sdk.sdkmanager().as_deref().map(shown);
    report.avdmanager = sdk.avdmanager().as_deref().map(shown);
    report.system_images = sdk.system_images();

    if report.adb.is_none() {
        report.missing.push(Missing {
            id: "adb",
            title: "Android SDK Platform-Tools are not installed".into(),
            fix: "They let Aurora install apps, read logs and see the screen's buttons. In Android Studio: Settings → Languages & Frameworks → Android SDK → SDK Tools → Android SDK Platform-Tools.".into(),
            package: Some("platform-tools".into()),
        });
    }
    if report.emulator.is_none() {
        report.missing.push(Missing {
            id: "emulator",
            title: "The Android Emulator is not installed".into(),
            fix: "It runs the virtual phone. In Android Studio: Settings → Languages & Frameworks → Android SDK → SDK Tools → Android Emulator.".into(),
            package: Some("emulator".into()),
        });
    }
    if !report.phones.iter().any(|phone| phone.runnable) {
        report.missing.push(Missing {
            id: "phone",
            title: "No virtual phone is set up".into(),
            fix: "In Android Studio: Device Manager → Create Virtual Device, pick a phone (a Pixel is a good start) and a system image, then Finish.".into(),
            package: None,
        });
    }
    report.ready = report.missing.is_empty();
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sdk_at(root: &Path, parts: &[&str]) {
        for part in parts {
            let file = root.join(part);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, b"x").unwrap();
        }
    }

    fn adb_rel() -> String {
        format!("platform-tools/{}", exe("adb"))
    }

    fn emulator_rel() -> String {
        format!("emulator/{}", exe("emulator"))
    }

    #[test]
    fn the_setting_wins_and_a_wrong_setting_is_reported_not_skipped() {
        let chosen = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        sdk_at(home.path(), &[&adb_rel()]);
        let inputs = LookupInputs {
            setting: Some(chosen.path().to_path_buf()),
            android_home: Some(home.path().to_path_buf()),
            ..Default::default()
        };
        // The chosen folder is empty: say so, do not fall back to ANDROID_HOME.
        assert_eq!(lookup(&inputs), Lookup::SettingIsNotAnSdk(chosen.path().to_path_buf()));
        sdk_at(chosen.path(), &[&emulator_rel()]);
        assert_eq!(
            lookup(&inputs),
            Lookup::Found(Sdk { root: chosen.path().to_path_buf(), source: SdkSource::Setting })
        );
    }

    #[test]
    fn the_environment_comes_before_the_default_folder() {
        let home = tempfile::tempdir().unwrap();
        let default = tempfile::tempdir().unwrap();
        sdk_at(home.path(), &[&adb_rel()]);
        sdk_at(default.path(), &[&adb_rel()]);
        let inputs = LookupInputs {
            android_home: Some(home.path().to_path_buf()),
            default_folder: Some(default.path().to_path_buf()),
            ..Default::default()
        };
        assert!(matches!(lookup(&inputs), Lookup::Found(Sdk { source: SdkSource::AndroidHome, .. })));
        let without_env = LookupInputs { android_home: None, ..inputs };
        assert!(matches!(lookup(&without_env), Lookup::Found(Sdk { source: SdkSource::DefaultFolder, .. })));
    }

    #[test]
    fn an_adb_on_the_path_finds_its_sdk() {
        let root = tempfile::tempdir().unwrap();
        sdk_at(root.path(), &[&adb_rel()]);
        let inputs = LookupInputs { path_dirs: vec![root.path().join("platform-tools")], ..Default::default() };
        assert_eq!(
            lookup(&inputs),
            Lookup::Found(Sdk { root: root.path().to_path_buf(), source: SdkSource::AdbOnPath })
        );
        // A stray adb that is not inside platform-tools tells nothing about an SDK.
        let stray = tempfile::tempdir().unwrap();
        sdk_at(stray.path(), &[&exe("adb")]);
        let inputs = LookupInputs { path_dirs: vec![stray.path().to_path_buf()], ..Default::default() };
        assert_eq!(lookup(&inputs), Lookup::NotFound);
    }

    #[test]
    fn a_machine_with_nothing_gets_one_item_that_says_what_to_install() {
        let report = report_for(&LookupInputs::default(), &None);
        assert!(!report.ready);
        assert_eq!(report.missing.len(), 1);
        assert_eq!(report.missing[0].id, "sdk");
        assert!(report.missing[0].fix.contains("Android Studio"));
    }

    #[test]
    fn a_partial_sdk_lists_each_missing_piece_with_its_package() {
        let root = tempfile::tempdir().unwrap();
        sdk_at(root.path(), &["platforms/android-36/android.jar"]);
        let inputs = LookupInputs { android_home: Some(root.path().to_path_buf()), ..Default::default() };
        let report = report_for(&inputs, &None);
        let ids: Vec<&str> = report.missing.iter().map(|m| m.id).collect();
        assert_eq!(ids, ["adb", "emulator", "phone"]);
        assert_eq!(report.missing[0].package.as_deref(), Some("platform-tools"));
        assert_eq!(report.missing[1].package.as_deref(), Some("emulator"));
    }

    #[test]
    fn system_images_are_named_the_way_sdkmanager_names_them() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("system-images/android-36/google_apis/x86_64")).unwrap();
        let sdk = Sdk { root: root.path().to_path_buf(), source: SdkSource::Setting };
        assert_eq!(sdk.system_images(), ["system-images;android-36;google_apis;x86_64"]);
    }

    /// Diagnostic, not a check: `cargo test --lib phone::sdk -- --ignored --nocapture`
    /// prints what THIS machine would show on the settings page.
    #[test]
    #[ignore]
    fn print_setup_report_for_this_machine() {
        eprintln!("{}", serde_json::to_string_pretty(&setup_report()).unwrap());
    }
}
