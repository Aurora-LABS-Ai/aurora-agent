//! The windows that open over the screen: the chat list, the model list and
//! its pages, the themes, the settings, and what choosing a row in them does.

use crate::terminal_app::checklist::Checklist;
use crate::terminal_app::commands;
use crate::terminal_app::data::{self, Mode};
use crate::terminal_app::engine::{ChatRow, Opened};
use crate::terminal_app::models::ModelChoice;
use crate::terminal_app::picker::{Kind, Picker, Row, Section};
use crate::terminal_app::switches;

use super::{App, Focus, Screen, Window};

impl App {
    // ── The windows ──────────────────────────────────────────────────────────

    /// `/chats`: this project's chats.
    pub(super) fn open_chats(&mut self) {
        let Some(link) = &self.link else {
            self.say("Aurora is still starting. Try /chats again in a moment.");
            return;
        };
        link.list_chats(self.data.path.clone());
        self.window = Some(Window::List(Picker::new(Kind::Chats, "Chats in this project", "↑↓ move · Enter open · Esc close")));
    }

    pub(super) fn show_chats(&mut self, result: Result<Vec<ChatRow>, String>) {
        let current = self.thread_id.clone();
        let Some(Window::List(picker)) = self.window.as_mut().filter(|w| matches!(w, Window::List(p) if p.kind == Kind::Chats)) else { return };
        match result {
            Ok(chats) => {
                let now = chrono::Utc::now();
                let row = |chat: &ChatRow| Row {
                    detail: data::ago(&chat.updated_at, now),
                    current: current.as_deref() == Some(chat.id.as_str()),
                    id: chat.id.clone(),
                    title: chat.title.clone(),
                };
                // Pinned first under their own heading, as in the app's list.
                let pinned: Vec<Row> = chats.iter().filter(|c| c.pinned).map(row).collect();
                let recent: Vec<Row> = chats.iter().filter(|c| !c.pinned).map(row).collect();
                let named = !pinned.is_empty();
                picker.show(vec![
                    Section { head: Some("Pinned".to_string()), rows: pinned },
                    Section { head: named.then(|| "Recent".to_string()), rows: recent },
                ]);
            }
            Err(error) => picker.fail(error),
        }
    }

    /// `/model`, or a click on the model's name: the model list, in the
    /// desktop app's order.
    pub(super) fn open_models(&mut self) {
        let mut picker = Picker::new(Kind::Models, "Model for this chat", "↑↓ move · Enter choose · → open · ← back · Esc close");
        match (self.menu_loader)() {
            Ok(menu) => {
                let current = self.current_model();
                picker.search_through(menu.providers.iter().flat_map(|g| &g.models).map(|m| model_row(m, true, current.as_deref())).collect());
                self.menu = menu;
                self.window = Some(Window::List(picker));
                self.model_page("short");
            }
            Err(error) => {
                picker.fail(error);
                self.window = Some(Window::List(picker));
            }
        }
    }

    fn current_model(&self) -> Option<String> {
        self.model.as_ref().ok().map(|line| line.selection.clone())
    }

    /// Show one page of the model list: "short" (this chat's model and the
    /// most used), "all" (the providers), or one provider's models.
    fn model_page(&mut self, page: &str) {
        let current = self.current_model();
        let now = current.as_deref().and_then(|selection| self.menu.find(selection));
        let used = self.menu.most_used_besides(current.as_deref());
        // Nothing used yet (a fresh install): open on every provider.
        let page = if page == "short" && now.is_none() && used.is_empty() { "all" } else { page };
        let to = |id: &str, title: &str, detail: String| Row { id: format!("page:{id}"), title: title.to_string(), detail, current: false };
        let sections = match page {
            "short" => vec![
                Section { head: Some("This chat".to_string()), rows: now.iter().map(|m| model_row(m, true, current.as_deref())).collect() },
                Section { head: Some("Most used".to_string()), rows: used.iter().map(|m| model_row(m, true, current.as_deref())).collect() },
                Section { head: None, rows: vec![to("all", "All providers", format!("{} ›", self.menu.providers.len()))] },
            ],
            "all" => vec![
                Section { head: None, rows: if now.is_some() || !used.is_empty() { vec![to("short", "‹ Most used", String::new())] } else { Vec::new() } },
                Section {
                    head: Some("Providers, in Settings' order".to_string()),
                    rows: self.menu.providers.iter().map(|g| to(&g.id, &g.name, format!("{} model{} ›", g.models.len(), if g.models.len() == 1 { "" } else { "s" }))).collect(),
                },
            ],
            provider => match self.menu.providers.iter().find(|g| g.id == provider) {
                Some(group) => vec![
                    Section { head: None, rows: vec![to("all", "‹ All providers", String::new())] },
                    Section { head: Some(group.name.clone()), rows: group.models.iter().map(|m| model_row(m, false, current.as_deref())).collect() },
                ],
                None => return,
            },
        };
        if let Some(Window::List(picker)) = self.window.as_mut() {
            picker.page = page.to_string();
            picker.show(sections);
        }
    }

    /// ← in the model list: one page back out.
    pub(super) fn model_back(&mut self) {
        let Some(Window::List(picker)) = &self.window else { return };
        match picker.page.as_str() {
            "short" => {}
            "all" => self.model_page("short"),
            _ => self.model_page("all"),
        }
    }

    /// `/theme`: the themes, the one in use marked.
    pub(super) fn open_themes(&mut self) {
        let mut picker = Picker::new(Kind::Themes, "Theme", "↑↓ move · Enter choose · Esc close");
        let current = self.themes.theme().name.clone();
        let rows = self.themes.list.iter().map(|theme| Row { id: theme.name.clone(), title: theme.name.clone(), detail: String::new(), current: theme.name == current }).collect();
        picker.show(vec![Section { head: None, rows }]);
        self.window = Some(Window::List(picker));
    }

    /// The commands as a window: what a click on "/ commands" opens while a
    /// message is being written, so the message is left alone.
    pub(super) fn open_commands(&mut self) {
        let mut picker = Picker::new(Kind::Commands, "Commands", "↑↓ move · Enter run · Esc close");
        let rows = commands::ALL.iter().map(|(_, name, what)| Row { id: name.to_string(), title: format!("/{name}"), detail: what.to_string(), current: false }).collect();
        picker.show(vec![Section { head: None, rows }]);
        self.window = Some(Window::List(picker));
    }

    /// `/settings`: this screen's own switches.
    pub(super) fn open_settings(&mut self) {
        let mut picker = Picker::new(Kind::Settings, "Settings", "↑↓ move · Enter switch · Esc close");
        picker.show(self.switch_rows());
        self.window = Some(Window::List(picker));
    }

    fn switch_rows(&self) -> Vec<Section> {
        let rows = switches::ROWS
            .iter()
            .map(|(key, title)| Row { id: key.to_string(), title: title.to_string(), detail: if self.switches.is_on(key) { "On" } else { "Off" }.to_string(), current: false })
            .collect();
        vec![Section { head: None, rows }]
    }

    pub(super) fn said_theme(&mut self, saved: Result<(), String>) {
        let name = self.themes.theme().name.clone();
        match saved {
            Ok(()) => self.say(format!("Theme: {name}")),
            Err(error) => self.say(format!("Theme: {name} (not saved: {error})")),
        }
    }

    /// `/new`: back to the start screen for a new chat. The open one is saved
    /// already; `/chats` brings it back.
    pub(super) fn new_chat(&mut self) {
        if self.running().is_some() {
            self.say("Aurora is still working in this chat. Esc stops it; then /new starts another.");
            return;
        }
        if self.thread_id.is_none() && self.turns.is_empty() {
            return;
        }
        self.turns.clear();
        self.thread_id = None;
        self.title = None;
        self.turn_ended = None;
        self.waiting = None;
        self.hover = None;
        self.selection = None;
        self.checklist = Checklist::default();
        (self.scroll, self.last_total) = (0, 0);
        self.screen = Screen::Home;
        // A new chat starts on the model picked here, else on Settings'.
        self.model = match &self.picked_model {
            Some(pin) => (self.model_lookup)(Some(pin)),
            None => self.data.model.clone(),
        };
        self.mode = self.data.mode;
    }

    /// A row was chosen in the open list.
    pub(super) fn choose(&mut self) {
        let Some(Window::List(picker)) = &self.window else { return };
        let Some(row) = picker.chosen() else { return };
        match picker.kind {
            Kind::Models => {
                if let Some(page) = row.id.strip_prefix("page:") {
                    return self.model_page(page);
                }
                self.model = (self.model_lookup)(Some(&row.id));
                self.picked_model = Some(row.id);
                let when = if self.running().is_some() { ", from your next message" } else { "" };
                self.say(format!("Model: {}{when}", row.title));
            }
            Kind::Chats => {
                if self.thread_id.as_deref() != Some(row.id.as_str()) {
                    if self.running().is_some() {
                        self.say("Aurora is still working in this chat. Esc stops it; then open another.");
                        return;
                    }
                    if let Some(link) = &self.link {
                        link.open_chat(row.id);
                        self.say(format!("Opening “{}”…", row.title));
                    }
                }
            }
            Kind::Themes => {
                let saved = self.themes.choose(&row.id);
                self.said_theme(saved);
            }
            // The window closes first: the command may open one of its own.
            Kind::Commands => {
                self.window = None;
                if let Some((command, _, _)) = commands::ALL.iter().find(|(_, name, _)| *name == row.id) {
                    self.run(*command, false);
                }
                return;
            }
            // A switch flips in place; the window stays for the next one.
            Kind::Settings => {
                if let Err(error) = self.switches.flip(&row.id) {
                    self.say(error);
                }
                let rows = self.switch_rows();
                if let Some(Window::List(picker)) = self.window.as_mut() {
                    picker.refresh(rows);
                }
                return;
            }
        }
        self.window = None;
    }

    /// A saved chat arrived: it is the chat on screen now.
    pub(super) fn show_chat(&mut self, opened: Opened) {
        // A message was sent here while that chat was being read: this chat
        // is working now, and it stays. Say so, or "Opening…" would be the
        // last word on it.
        if self.running().is_some() {
            self.say(format!("“{}” was not opened: Aurora started working in this chat first.", opened.title));
            return;
        }
        // Whatever is open belongs to the chat that is leaving the screen (a
        // reader would go on showing its step under the new chat's turns).
        self.window = None;
        self.selection = None;
        self.turns = opened.turns;
        self.thread_id = Some(opened.thread_id);
        // When this chat's last turn ended is not known to this screen.
        self.turn_ended = None;
        self.title = Some(opened.title).filter(|title| !title.trim().is_empty());
        self.checklist = Checklist::default();
        self.checklist.set(&opened.checklist);
        self.waiting = None;
        self.hover = None;
        (self.scroll, self.last_total) = (0, 0);
        self.screen = Screen::Chat;
        self.focus = Focus::Composer;
        self.highlight = None;
        self.notice = None;
        // The chat is on its own model and mode, not on what was picked for
        // the one before it.
        self.picked_model = None;
        self.model = (self.model_lookup)(opened.model.as_deref());
        self.mode = match opened.mode {
            Some(crate::agent_runtime::ipc::AgentExecutionMode::Plan) => Mode::Plan,
            Some(_) => Mode::Agent,
            None => self.mode,
        };
    }
}

/// A model as a row of the list. Away from its provider's own page the row
/// names the provider too: two can serve the same model.
fn model_row(model: &ModelChoice, with_provider: bool, current: Option<&str>) -> Row {
    let detail = if with_provider { format!("{}  {}", model.context, model.provider).trim().to_string() } else { model.context.clone() };
    Row { id: model.selection.clone(), title: model.name.clone(), detail, current: current == Some(model.selection.as_str()) }
}
