//! Which cards are open, kept per chat under the card's first call, in the
//! native window's own folder.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

const FILE: &str = "work-cards.json";

#[derive(Default)]
pub(crate) struct OpenCards {
    folder: Option<PathBuf>,
    chats: HashMap<String, HashMap<String, bool>>,
}

impl OpenCards {
    pub fn load(folder: &Path) -> Self {
        let file = folder.join(FILE);
        let chats = match std::fs::read_to_string(&file) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
                eprintln!("aurora: {} is damaged: {error}", file.display());
                HashMap::new()
            }),
            Err(_) => HashMap::new(),
        };
        Self {
            folder: Some(folder.to_path_buf()),
            chats,
        }
    }

    pub fn is_open(&self, chat: &str, card: &str) -> bool {
        self.chats
            .get(chat)
            .and_then(|cards| cards.get(card))
            .copied()
            .unwrap_or(false)
    }

    pub fn set(&mut self, chat: &str, card: &str, open: bool) {
        let cards = self.chats.entry(chat.to_string()).or_default();
        if open {
            cards.insert(card.to_string(), true);
        } else {
            cards.remove(card);
        }
        if let Err(error) = self.save() {
            eprintln!("aurora: open cards were not saved: {error}");
        }
    }

    fn save(&self) -> std::io::Result<()> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        std::fs::create_dir_all(folder)?;
        let draft = folder.join(format!("{FILE}.new"));
        std::fs::write(&draft, serde_json::to_string(&self.chats)?)?;
        std::fs::rename(draft, folder.join(FILE))
    }
}
