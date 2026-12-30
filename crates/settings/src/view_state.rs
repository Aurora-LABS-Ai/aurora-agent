//! Which page and tabs were open last, kept beside the native look. It is this
//! window's own memory of where you were, not a setting of the engine.

use std::collections::BTreeMap;
use std::path::PathBuf;

const FILE: &str = "settings-view.json";

#[derive(Default)]
pub(crate) struct ViewState {
    path: Option<PathBuf>,
    values: BTreeMap<String, String>,
}

impl ViewState {
    /// A missing or unreadable file is simply a first visit.
    pub fn load(folder: Option<&PathBuf>) -> Self {
        let path = folder.map(|f| f.join(FILE));
        let values = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self { path, values }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn set(&mut self, key: &str, value: &str) {
        if self.get(key) == Some(value) {
            return;
        }
        self.values.insert(key.to_string(), value.to_string());
        let Some(path) = &self.path else { return };
        let written = serde_json::to_string(&self.values)
            .map_err(std::io::Error::from)
            .and_then(|text| {
                if let Some(folder) = path.parent() {
                    std::fs::create_dir_all(folder)?;
                }
                std::fs::write(path, text)
            });
        if let Err(error) = written {
            // Losing the remembered page is not worth a message on screen.
            eprintln!("settings: could not remember the open page: {error}");
        }
    }
}
