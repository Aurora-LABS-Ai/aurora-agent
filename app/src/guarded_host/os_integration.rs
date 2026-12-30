//! The `aurora` command and Explorer's right-click menu for the native window,
//! as today's Aurora installs them (`engine/src/cli.rs::install`), with one
//! difference: what was there before is kept, and Remove puts it back.
//!
//! Every function takes where it writes ([`Place`]), so tests use a made-up
//! registry key and folder.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_EXPAND_SZ, REG_SZ};
use winreg::{RegKey, RegValue};

/// What the `aurora` command or the menu runs now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    /// `"none"`, `"ours"` or `"other"`.
    pub state: &'static str,
    /// The program it runs.
    pub program: Option<String>,
}

pub struct Place {
    /// A key under `HKEY_CURRENT_USER` all others are under; empty for the
    /// real one.
    pub key_prefix: String,
    /// Where `aurora.cmd` and `agw.cmd` go.
    pub bin: PathBuf,
    /// Tell Windows that PATH or the menus changed.
    pub announce: bool,
}

const MENU: [(&str, &str); 3] = [
    (r"Software\Classes\Directory\shell\Aurora", "%1"),
    (r"Software\Classes\Directory\Background\shell\Aurora", "%V"),
    (r"Software\Classes\Drive\shell\Aurora", "%1"),
];
const LABEL: &str = "Open with Aurora";

/// What was there before the command was installed.
#[derive(Default, Serialize, Deserialize)]
struct CommandBefore {
    command: Option<String>,
    agw: Option<String>,
    added_to_path: bool,
}

/// What one menu key held before.
#[derive(Default, Serialize, Deserialize)]
struct MenuBefore {
    label: Option<String>,
    icon: Option<String>,
    command: Option<String>,
}

fn said(what: &str, error: std::io::Error) -> String {
    format!("{what}: {error}")
}

fn script(program: &Path) -> String {
    format!("@echo off\r\n\"{}\" %*", program.display())
}

/// The program a command script or a menu command starts.
fn program_in(text: &str) -> Option<String> {
    let start = text.find('"')? + 1;
    let end = start + text[start..].find('"')?;
    Some(text[start..end].to_string())
}

fn installed(found: Option<String>, ours: &Path) -> Installed {
    match found.as_deref().and_then(program_in) {
        Some(program) => Installed {
            state: if program.eq_ignore_ascii_case(&ours.to_string_lossy()) { "ours" } else { "other" },
            program: Some(program),
        },
        None => Installed { state: "none", program: None },
    }
}

fn optional(read: std::io::Result<String>) -> Result<Option<String>, std::io::Error> {
    match read {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

impl Place {
    /// The person's own: `~/.aurora-agent/bin`, which an update of the program
    /// leaves alone.
    pub fn here() -> Result<Self, String> {
        let folder = aurora_host::places::data_folder().ok_or("Windows did not say where your home folder is.")?;
        Ok(Self {
            key_prefix: String::new(),
            bin: folder.join("bin"),
            announce: true,
        })
    }

    fn key(&self, path: &str) -> String {
        if self.key_prefix.is_empty() {
            path.to_string()
        } else {
            format!(r"{}\{path}", self.key_prefix)
        }
    }

    fn file(&self, name: &str) -> Result<Option<String>, String> {
        let path = self.bin.join(name);
        optional(std::fs::read_to_string(&path)).map_err(|e| said(&format!("Could not read {}", path.display()), e))
    }

    fn write(&self, name: &str, text: Option<&str>) -> Result<(), String> {
        let path = self.bin.join(name);
        match text {
            Some(text) => std::fs::write(&path, text),
            None => match std::fs::remove_file(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                done => done,
            },
        }
        .map_err(|e| said(&format!("Could not change {}", path.display()), e))
    }

    // ── PATH ──

    fn user_path(&self) -> Result<(RegKey, Option<RegValue>), String> {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey_with_flags(self.key("Environment"), KEY_READ | KEY_SET_VALUE)
            .map_err(|e| said("Could not open your environment settings", e))?;
        let value = match key.get_raw_value("Path") {
            Ok(value) => Some(value),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(said("Could not read your PATH", e)),
        };
        Ok((key, value))
    }

    /// Put the folder on PATH or take it off, keeping the value's kind (a PATH
    /// with `%NAME%` in it stays one Windows expands). `true` if it changed.
    fn set_on_path(&self, on: bool) -> Result<bool, String> {
        let (key, value) = self.user_path()?;
        let kind = value.as_ref().map_or(REG_EXPAND_SZ, |v| v.vtype.clone());
        let text = match &value {
            Some(value) => {
                let wide: Vec<u16> = value.bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
                String::from_utf16_lossy(&wide).trim_end_matches('\0').to_string()
            }
            None => String::new(),
        };
        let bin = self.bin.to_string_lossy().to_string();
        let same = |entry: &str| entry.trim().trim_end_matches(['\\', '/']).eq_ignore_ascii_case(&bin);
        let mut entries: Vec<&str> = text.split(';').filter(|e| !e.trim().is_empty()).collect();
        if entries.iter().any(|e| same(e)) == on {
            return Ok(false);
        }
        if on {
            entries.push(&bin);
        } else {
            entries.retain(|e| !same(e));
        }
        let bytes = entries
            .join(";")
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        let vtype = if kind == REG_SZ { REG_SZ } else { REG_EXPAND_SZ };
        key.set_raw_value("Path", &RegValue { vtype, bytes })
            .map_err(|e| said("Could not change your PATH", e))?;
        if self.announce {
            announce_environment();
        }
        Ok(true)
    }

    // ── The `aurora` command ──

    pub fn command(&self, ours: &Path) -> Result<Installed, String> {
        Ok(installed(self.file("aurora.cmd")?, ours))
    }

    pub fn install_command(&self, ours: &Path) -> Result<(), String> {
        std::fs::create_dir_all(&self.bin).map_err(|e| said(&format!("Could not make {}", self.bin.display()), e))?;
        let mut before: CommandBefore = self
            .file("native-before.json")?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        // Kept once: installing again must not remember our own as "before".
        if self.command(ours)?.state != "ours" {
            before.command = self.file("aurora.cmd")?;
            before.agw = self.file("agw.cmd")?;
        }
        before.added_to_path |= self.set_on_path(true)?;
        let kept = serde_json::to_string(&before).map_err(|e| e.to_string())?;
        self.write("native-before.json", Some(&kept))?;
        self.write("aurora.cmd", Some(&script(ours)))?;
        self.write("agw.cmd", Some("@echo off\r\n\"%~dp0aurora.cmd\" --agent %*"))
    }

    /// Put back what was there before. Refused when the command no longer runs
    /// this window's program: it is another Aurora's now.
    pub fn remove_command(&self, ours: &Path) -> Result<(), String> {
        if self.command(ours)?.state != "ours" {
            return Err("The aurora command is not this window's any more, so it was left as it is.".into());
        }
        let before: CommandBefore = self
            .file("native-before.json")?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        self.write("aurora.cmd", before.command.as_deref())?;
        self.write("agw.cmd", before.agw.as_deref())?;
        if before.command.is_none() && before.added_to_path {
            self.set_on_path(false)?;
        }
        self.write("native-before.json", None)
    }

    // ── Explorer's right-click menu ──

    fn value(&self, key: &str, name: &str) -> Result<Option<String>, String> {
        match RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(self.key(key), KEY_READ) {
            Ok(key) => optional(key.get_value::<String, _>(name)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
        .map_err(|e| said("Could not read the right-click menu", e))
    }

    fn set_value(&self, key: &str, name: &str, value: &str) -> Result<(), String> {
        RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(self.key(key))
            .and_then(|(key, _)| key.set_value(name, &value))
            .map_err(|e| said("Could not write the right-click menu", e))
    }

    fn menu_command(&self, key: &str) -> Result<Option<String>, String> {
        self.value(&format!(r"{key}\command"), "")
    }

    /// The menu's state, from its folder entry.
    pub fn menu(&self, window: &Path) -> Result<Installed, String> {
        Ok(installed(self.menu_command(MENU[0].0)?, window))
    }

    pub fn install_menu(&self, window: &Path) -> Result<(), String> {
        std::fs::create_dir_all(&self.bin).map_err(|e| said(&format!("Could not make {}", self.bin.display()), e))?;
        if self.menu(window)?.state != "ours" {
            let mut before = Vec::new();
            for (key, _) in MENU {
                before.push(MenuBefore {
                    label: self.value(key, "")?,
                    icon: self.value(key, "Icon")?,
                    command: self.menu_command(key)?,
                });
            }
            let kept = serde_json::to_string(&before).map_err(|e| e.to_string())?;
            self.write("native-menu-before.json", Some(&kept))?;
        }
        let exe = window.to_string_lossy();
        for (key, folder) in MENU {
            self.set_value(key, "", LABEL)?;
            self.set_value(key, "Icon", &exe)?;
            self.set_value(&format!(r"{key}\command"), "", &format!("\"{exe}\" --open \"{folder}\""))?;
        }
        if self.announce {
            announce_menus();
        }
        Ok(())
    }

    pub fn remove_menu(&self, window: &Path) -> Result<(), String> {
        if self.menu(window)?.state != "ours" {
            return Err("The right-click menu is not this window's any more, so it was left as it is.".into());
        }
        let before: Vec<MenuBefore> = self
            .file("native-menu-before.json")?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        for (i, (key, _)) in MENU.iter().enumerate() {
            match hkcu.delete_subkey_all(self.key(key)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(said("Could not remove the right-click menu", e)),
            }
            let Some(MenuBefore { label, icon, command: Some(command) }) = before.get(i) else {
                continue;
            };
            if let Some(label) = label {
                self.set_value(key, "", label)?;
            }
            if let Some(icon) = icon {
                self.set_value(key, "Icon", icon)?;
            }
            self.set_value(&format!(r"{key}\command"), "", command)?;
        }
        if self.announce {
            announce_menus();
        }
        self.write("native-menu-before.json", None)
    }
}

fn announce_environment() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };
    let what: Vec<u16> = "Environment\0".encode_utf16().collect();
    let mut result = 0usize;
    // SAFETY: the text lives until the call returns, and the call is bounded.
    unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, what.as_ptr() as isize, SMTO_ABORTIFHUNG, 1000, &mut result);
    }
}

fn announce_menus() {
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    // SAFETY: this event takes no items.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
}

#[cfg(test)]
mod tests;
