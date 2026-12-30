//! The terminal app's own switches (`/settings`), kept in
//! `~/.aurora/terminal.yaml` beside the theme.
//!
//! Only what belongs to this screen. Everything about the agent (models,
//! tools, approvals) is Aurora's Settings, shared with the desktop app.

use std::path::PathBuf;

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switches {
    /// The app takes clicks and the wheel. Off: the terminal keeps the mouse,
    /// so text is selected the normal way, and everything is done by keys.
    pub mouse: bool,
    /// Ctrl+C while Aurora works asks once before it stops the turn and quits.
    pub ask_before_quit: bool,
    /// The spinner turns and the wordmark's light passes.
    pub motion: bool,
    /// `None` in tests: nothing is read or written.
    path: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Saved {
    mouse: Option<bool>,
    ask_before_quit: Option<bool>,
    motion: Option<bool>,
}

/// Each switch: its key in the file, and what its row in `/settings` says.
pub const ROWS: [(&str, &str); 3] = [
    ("mouse", "Mouse: clicks and the wheel (off: select text the normal way)"),
    ("ask-before-quit", "Ask before quitting while Aurora works"),
    ("motion", "Motion: the spinner and the wordmark's light"),
];

impl Switches {
    pub fn load() -> Self {
        let path = super::theme::file_path();
        let raw = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let mut switches = Self::from_yaml(raw.as_deref());
        switches.path = path;
        switches
    }

    /// From the file's text. A file that cannot be read is the theme
    /// loader's to report; here it only means every switch keeps its default.
    fn from_yaml(raw: Option<&str>) -> Self {
        let saved: Saved = raw.and_then(|raw| serde_yaml::from_str(raw).ok()).unwrap_or_default();
        Self {
            mouse: saved.mouse.unwrap_or(true),
            ask_before_quit: saved.ask_before_quit.unwrap_or(true),
            // The older wish for no motion, from before there was a switch.
            motion: saved.motion.unwrap_or_else(|| std::env::var_os("AURORA_REDUCE_MOTION").is_none()),
            path: None,
        }
    }

    #[cfg(test)]
    pub fn for_tests() -> Self {
        Self { mouse: true, ask_before_quit: true, motion: false, path: None }
    }

    pub fn is_on(&self, key: &str) -> bool {
        match key {
            "mouse" => self.mouse,
            "ask-before-quit" => self.ask_before_quit,
            _ => self.motion,
        }
    }

    /// Flip one switch and remember it. `Err` says why it could not be
    /// saved; the switch itself still changed.
    pub fn flip(&mut self, key: &str) -> Result<(), String> {
        let on = !self.is_on(key);
        match key {
            "mouse" => self.mouse = on,
            "ask-before-quit" => self.ask_before_quit = on,
            "motion" => self.motion = on,
            _ => return Ok(()),
        }
        let Some(path) = &self.path else { return Ok(()) };
        let existing = std::fs::read_to_string(path).ok();
        let text = super::theme::with_key_line(existing.as_deref(), key, if on { "true" } else { "false" });
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("could not save the setting: {e}"))?;
        }
        std::fs::write(path, text).map_err(|e| format!("could not save the setting to {}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::theme::with_key_line;

    #[test]
    fn switches_are_on_until_the_file_says_otherwise() {
        let s = Switches::from_yaml(Some("theme: teal\nmouse: false\nask-before-quit: false\nmotion: true\n"));
        assert_eq!((s.mouse, s.ask_before_quit, s.motion), (false, false, true));
        let s = Switches::from_yaml(Some("theme: teal\n"));
        assert!(s.mouse && s.ask_before_quit);
        assert!(Switches::from_yaml(Some("{not yaml")).mouse, "a broken file leaves the defaults");
    }

    #[test]
    fn flipping_changes_the_switch_and_its_row() {
        let mut s = Switches::for_tests();
        assert!(s.is_on("mouse"));
        s.flip("mouse").expect("nothing to save in a test");
        assert!(!s.is_on("mouse") && s.is_on("ask-before-quit"));
    }

    #[test]
    fn saving_a_switch_keeps_the_rest_of_the_file() {
        let text = "# mine\ntheme: teal\nthemes:\n  a:\n    from: blue\n";
        let once = with_key_line(Some(text), "mouse", "false");
        assert_eq!(once, format!("{text}mouse: false\n"), "a new key goes on its own line at the end");
        assert_eq!(with_key_line(Some(&once), "mouse", "true"), format!("{text}mouse: true\n"), "a key already there is changed in place");
        assert!(with_key_line(None, "motion", "false").ends_with("motion: false\n"), "no file yet: the guide, then the key");
        assert!(Switches::from_yaml(Some(&once)).ask_before_quit && !Switches::from_yaml(Some(&once)).mouse);
    }
}
