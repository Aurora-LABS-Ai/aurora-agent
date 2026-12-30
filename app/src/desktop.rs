//! "Open in File Explorer" and "Open in terminal": two commands only a desktop
//! window answers (`commands/mod.rs::reveal_in_explorer`, `open_in_terminal`),
//! answered here so that the side panel can ask as today's does.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use aurora_host::{async_trait, Host};
use serde_json::Value;

pub const REVEAL: &str = "reveal_in_explorer";
pub const TERMINAL: &str = "open_in_terminal";

/// The host with these two answered on this PC.
pub struct Desktop(pub Arc<dyn Host>);

#[async_trait]
impl Host for Desktop {
    async fn call(&self, command: &str, args: Value) -> Result<Value, String> {
        match command {
            REVEAL => reveal(&path_of(&args)?).map(|()| Value::Null),
            TERMINAL => terminal(&path_of(&args)?).map(|()| Value::Null),
            _ => self.0.call(command, args).await,
        }
    }

    fn events(&self, name: &str) -> async_channel::Receiver<Value> {
        self.0.events(name)
    }
}

fn path_of(args: &Value) -> Result<PathBuf, String> {
    let path = PathBuf::from(args["path"].as_str().ok_or("no path was given")?);
    if path.exists() {
        Ok(path)
    } else {
        Err(format!("Path does not exist: {}", path.display()))
    }
}

/// What Explorer is told: a file is selected in its folder, a folder is opened.
fn explorer_argument(path: &Path, is_file: bool) -> String {
    let shown = path.to_string_lossy().replace('/', "\\");
    if is_file {
        format!("/select,{shown}")
    } else {
        shown
    }
}

/// The folder a terminal starts in: the folder itself, or the file's.
fn terminal_folder(path: &Path, is_dir: bool) -> PathBuf {
    match path.parent() {
        Some(parent) if !is_dir => parent.to_path_buf(),
        _ => path.to_path_buf(),
    }
}

/// A folder in Explorer, never "open": a path that is a file would be run.
pub fn open_folder(path: &Path) -> Result<(), String> {
    if !path.is_dir() {
        return Err(format!("Not opened: {} is not a folder.", path.display()));
    }
    reveal(path)
}

fn reveal(path: &Path) -> Result<(), String> {
    Command::new("explorer")
        .arg(explorer_argument(path, path.is_file()))
        .spawn()
        .map(drop)
        .map_err(|error| format!("Failed to open File Explorer: {error}"))
}

/// Windows Terminal, else PowerShell in a window of its own.
fn terminal(path: &Path) -> Result<(), String> {
    let folder = terminal_folder(path, path.is_dir());
    if Command::new("wt").arg("-d").arg(&folder).spawn().is_ok() {
        return Ok(());
    }
    Command::new("cmd")
        .args(["/c", "start", "powershell", "-NoExit"])
        .current_dir(&folder)
        .spawn()
        .map(drop)
        .map_err(|error| format!("Failed to open a terminal: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_selected_and_a_folder_opened() {
        assert_eq!(explorer_argument(Path::new("C:/a/b.txt"), true), "/select,C:\\a\\b.txt");
        assert_eq!(explorer_argument(Path::new("C:/a"), false), "C:\\a");
        assert_eq!(terminal_folder(Path::new("C:\\a\\b.txt"), false), PathBuf::from("C:\\a"));
        assert_eq!(terminal_folder(Path::new("C:\\a"), true), PathBuf::from("C:\\a"));
    }

    #[test]
    fn a_file_is_never_opened_as_a_folder() {
        let file = std::env::current_exe().expect("this program");
        assert!(open_folder(&file).unwrap_err().starts_with("Not opened"));
        assert!(open_folder(Path::new("Z:\\no\\such\\thing")).is_err());
    }

    #[test]
    fn a_missing_path_is_said_and_nothing_starts() {
        let gone = serde_json::json!({"path": "Z:\\no\\such\\thing"});
        assert!(path_of(&gone).unwrap_err().starts_with("Path does not exist"));
        assert!(path_of(&serde_json::json!({})).is_err());
    }
}
