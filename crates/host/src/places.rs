//! The one folder of the person's own things, `~/.aurora-agent`, as the parts
//! of the window find it. The engine says the same in `engine/src/paths.rs`,
//! which lists what is where; a test below holds the two together.

use std::path::PathBuf;

const NAME: &str = ".aurora-agent";

/// Names another data folder for the engine and the window (`--data`, tests).
pub const DATA_OVERRIDE: &str = "AURORA_DATA_ROOT";
/// Names another folder for the window's own files.
pub const WINDOW_OVERRIDE: &str = "AURORA_WINDOW_FOLDER";

fn named(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable).filter(|path| !path.is_empty()).map(PathBuf::from)
}

/// Everything: chats, sign-ins, settings, logs.
pub fn data_folder() -> Option<PathBuf> {
    named(DATA_OVERRIDE).or_else(|| Some(std::env::home_dir()?.join(NAME)))
}

/// The window's own files: its place, its look, unsent words.
pub fn window_folder() -> Option<PathBuf> {
    named(WINDOW_OVERRIDE).or_else(|| Some(data_folder()?.join("settings")))
}

/// Chromium's profile, history and log.
pub fn browser_folder() -> Option<PathBuf> {
    // A window on made-up data keeps its browser with it.
    match named(WINDOW_OVERRIDE) {
        Some(folder) => Some(folder.join("browser")),
        None => Some(data_folder()?.join("browser")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_and_the_window_name_the_same_folder() {
        let engine = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../engine/src/paths.rs"),
        )
        .expect("the engine's list of places");
        assert!(engine.contains(&format!("const ROOT_NAME: &str = \"{NAME}\";")));
        assert!(engine.contains("ensure_subdir(\"settings\")"), "the window's files are in the engine's settings");
        assert!(engine.contains(&format!("\"{DATA_OVERRIDE}\"")));
    }

    #[test]
    fn all_of_it_is_in_the_one_folder() {
        if named(DATA_OVERRIDE).is_some() || named(WINDOW_OVERRIDE).is_some() {
            return;
        }
        let all = data_folder().expect("a home");
        assert!(all.ends_with(NAME));
        assert_eq!(window_folder(), Some(all.join("settings")));
        assert_eq!(browser_folder(), Some(all.join("browser")));
    }
}
