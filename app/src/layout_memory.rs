//! What was open, from one start to the next: both panels and the chat list's
//! width, the page, the chat, and which projects are folded. Kept in
//! `native-layout.json` in the window's own folder; a sample run neither reads
//! nor writes it. Written from one place, a moment after anything changed.

use std::collections::BTreeMap;

use aurora_theme as theme;
use gpui_kit::{Context, Window};
use serde_json::{json, Value};

use crate::{app_log, look, pages::Page, shell::Shell};

const FILE: &str = "native-layout.json";

#[derive(Clone, Debug, PartialEq)]
pub struct Memory {
    pub chats_open: bool,
    /// The chat list's width as the person dragged it, in pixels.
    pub rail_width: Option<f32>,
    pub panel_open: bool,
    pub page: Page,
    /// The open chat; `None` for a new one not yet written.
    pub chat: Option<String>,
    /// The project it is in (empty for Aurora Chat).
    pub root: Option<String>,
    /// Project folder to whether it is unfolded.
    pub projects: BTreeMap<String, bool>,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            chats_open: true,
            rail_width: None,
            panel_open: false,
            page: Page::Home,
            chat: None,
            root: None,
            projects: BTreeMap::new(),
        }
    }
}

const PAGES: [(&str, Page); 6] = [
    ("home", Page::Home),
    ("images", Page::Images),
    ("library", Page::Library),
    ("providers", Page::Providers),
    ("plugins", Page::Plugins),
    ("settings", Page::Settings),
];

/// The page's name as `--page` takes it.
pub fn page_name(page: Page) -> &'static str {
    PAGES.iter().find(|(_, p)| *p == page).map_or("home", |(name, _)| name)
}

fn read(words: &str) -> Memory {
    let value: Value = serde_json::from_str(words).unwrap_or_default();
    let fresh = Memory::default();
    let word = |key: &str| value[key].as_str().map(str::to_string);
    Memory {
        chats_open: value["chatsOpen"].as_bool().unwrap_or(fresh.chats_open),
        rail_width: value["railWidth"].as_f64().map(|w| w as f32),
        panel_open: value["panelOpen"] == true,
        page: PAGES
            .iter()
            .find(|(name, _)| value["page"] == *name)
            .map_or(Page::Home, |(_, page)| *page),
        chat: word("chat"),
        root: word("root"),
        projects: value["projects"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(root, open)| Some((root.clone(), open.as_bool()?)))
            .collect(),
    }
}

fn words(memory: &Memory) -> String {
    json!({
        "chatsOpen": memory.chats_open,
        "railWidth": memory.rail_width,
        "panelOpen": memory.panel_open,
        "page": page_name(memory.page),
        "chat": memory.chat,
        "root": memory.root,
        "projects": memory.projects,
    })
    .to_string()
}

pub fn load() -> Memory {
    look::folder()
        .and_then(|folder| std::fs::read_to_string(folder.join(FILE)).ok())
        .map_or_else(Memory::default, |words| read(&words))
}

impl Shell {
    fn memory_now(&self, cx: &Context<Self>) -> Memory {
        // Before the lists are read there is no chat to name: keep the saved
        // one, so a window closed at once forgets nothing.
        let found = self.selected.as_ref().and_then(|id| self.rail.find(id));
        let (chat, root) = match found {
            Some((project, chat)) => (
                (!chat.updated_at.is_empty()).then(|| chat.id.clone()),
                Some(project.root.clone()),
            ),
            None => (self.remembered.chat.clone(), self.remembered.root.clone()),
        };
        let mut projects = self.remembered.projects.clone();
        for group in &self.rail.groups {
            projects.insert(group.project.root.clone(), group.open);
        }
        Memory {
            chats_open: self.chats_open,
            rail_width: self.rail_width,
            panel_open: match &self.dock {
                Some(dock) => dock.read(cx).is_open(),
                None => self.remembered.panel_open,
            },
            // Not yet gone to the saved page: it is still the one.
            page: if self.options.page.is_some() {
                self.remembered.page
            } else {
                self.page
            },
            chat,
            root,
            projects,
        }
    }

    /// Called on every draw; writes only when something here changed.
    pub fn remember_layout(&mut self, cx: &mut Context<Self>) {
        if self.options.sample {
            return;
        }
        let now = self.memory_now(cx);
        if now == self.remembered {
            return;
        }
        self.remembered = now;
        let wait = cx.background_executor().timer(theme::motion::SLOW);
        let text = words(&self.remembered);
        // Replacing the task drops the write that had not happened yet.
        self.layout_write = Some(cx.background_executor().spawn(async move {
            wait.await;
            write(&text);
        }));
    }

    /// The window is closing: nothing waits.
    pub fn remember_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.sample {
            return;
        }
        self.remembered = self.memory_now(cx);
        self.layout_write = None;
        write(&words(&self.remembered));
        if let Some(place) = crate::placement::current(window) {
            self.place_write = None;
            crate::placement::keep(place);
        }
    }

    /// The window was moved or resized.
    pub fn remember_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.sample {
            return;
        }
        let Some(place) = crate::placement::current(window) else {
            return;
        };
        let wait = cx.background_executor().timer(theme::motion::SLOW);
        self.place_write = Some(cx.background_executor().spawn(async move {
            wait.await;
            crate::placement::keep(place);
        }));
    }
}

fn write(words: &str) {
    let Some(folder) = look::folder() else {
        return;
    };
    let part = folder.join(format!("{FILE}.writing"));
    let written = std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(&part, words))
        .and_then(|()| std::fs::rename(&part, folder.join(FILE)));
    if let Err(error) = written {
        app_log::warn(&format!("what was open was not remembered: {error}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_open_is_read_back() {
        let memory = Memory {
            chats_open: false,
            rail_width: Some(260.0),
            panel_open: true,
            page: Page::Plugins,
            chat: Some("abc".into()),
            root: Some(String::new()),
            projects: [("e:\\a".to_string(), false)].into(),
        };
        assert_eq!(read(&words(&memory)), memory);
        assert_eq!(read("not json"), Memory::default());
    }
}
