//! Aurora's native right dock. The workspace owns the layout; only the selected
//! tab owns a mounted view. Closing a tab never puts its body into history.

mod addresses;
pub mod agents;
mod editor;
mod file_row;
pub use addresses::{normalize_address, Browsing};
pub mod files;
mod layout;
pub use editor::{CloseTab, FileEditor};
pub mod chips;
pub mod details;
mod edge;
pub mod memory;
pub mod phone;
pub mod review;
mod review_of;
mod strip;
pub mod terminal;
/// Show a conversation of a project: `(chat id, project root)`.
pub type OpenChat = dyn Fn(&str, &str, &mut Window, &mut App);
pub use edge::resize_edge;
mod launcher;
#[cfg(test)]
mod tests;

use aurora_theme::{Role, TextRole};
use aurora_host::Host;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
pub use layout::{Id, Kind, Snapshot, Surface, Tab};
use layout::{Layout, Mount};
use std::{collections::HashMap, sync::Arc};

/// No captured entity or cached page in the routing table. A factory builds a
/// page on demand and its entity owns all of that page's tasks and subscriptions.
pub type Factory = fn(&Tab, Arc<dyn Host>, &mut Window, &mut App) -> AnyView;

/// A list with its scrollbar, taking the room that is left.
pub(crate) fn fill<H: ui::ScrollPlace>(
    id: impl Into<ElementId>,
    list: impl IntoElement,
    handle: &H,
) -> Div {
    fit(id, list, handle).flex_1()
}

/// The same for a list that is only as tall as its rows, up to its limit.
pub(crate) fn fit<H: ui::ScrollPlace>(
    id: impl Into<ElementId>,
    list: impl IntoElement,
    handle: &H,
) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .min_h_0()
        .child(list)
        .child(ui::scroll_bars(id, handle))
}

/// Draws a second conversation in its tab. The tab's `key` is the chat id and
/// `surface` says which side it belongs to. The view is asked for again each
/// time the tab is shown, so the window keeps its own entity per chat.
pub type ChatBody = dyn Fn(&Tab, &mut Window, &mut App) -> AnyView;

#[derive(Default)]
pub struct Registry {
    factories: HashMap<Kind, Factory>,
    terminal: Option<Option<String>>,
    editor: Option<std::rc::Rc<dyn FileEditor>>,
    agents: Option<String>,
    /// Review turned to another chat: it and its project (`review_of.rs`).
    review_of: Option<(String, String)>,
    files: Option<String>,
    open_chat: Option<std::rc::Rc<OpenChat>>,
    phone: Option<std::rc::Rc<phone::Hooks>>,
    chat_body: Option<std::rc::Rc<ChatBody>>,
    browsing: Option<std::rc::Rc<Browsing>>,
    add_to_message: Option<std::rc::Rc<terminal::AddText>>,
}

impl Registry {
    /// What takes a terminal's selected lines into the message box.
    pub fn with_add_to_message(
        mut self,
        add: impl Fn(&str, &str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.add_to_message = Some(std::rc::Rc::new(add));
        self
    }

    /// Addresses on the New tab page. Needs `Kind::Browser` registered too.
    pub fn with_browsing(mut self, browsing: Browsing) -> Self {
        self.browsing = Some(std::rc::Rc::new(browsing));
        self
    }

    pub fn with(mut self, kind: Kind, factory: Factory) -> Self {
        assert_ne!(kind, Kind::New, "New tab belongs to the frame");
        self.factories.insert(kind, factory);
        self
    }

    fn supports(&self, kind: Kind) -> bool {
        matches!(kind, Kind::New | Kind::Session | Kind::Project)
            || (kind == Kind::Files && self.files.is_some())
            || (kind == Kind::Phone && self.phone.is_some())
            || (matches!(kind, Kind::Agents | Kind::Agent | Kind::Review) && self.agents.is_some())
            || self.factories.contains_key(&kind)
            || (kind == Kind::Chat && self.chat_body.is_some())
            || (kind == Kind::Terminal && self.terminal.is_some())
    }

    /// The Phone tab, with what only the window can do for it.
    pub fn with_phone(mut self, hooks: phone::Hooks) -> Self {
        self.phone = Some(std::rc::Rc::new(hooks));
        self
    }

    /// What a click on a conversation in Project details does.
    pub fn with_open_chat(
        mut self,
        open: impl Fn(&str, &str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.open_chat = Some(std::rc::Rc::new(open));
        self
    }

    /// The side-chat tab, drawn by the window.
    pub fn with_chat_body(
        mut self,
        body: impl Fn(&Tab, &mut Window, &mut App) -> AnyView + 'static,
    ) -> Self {
        self.chat_body = Some(std::rc::Rc::new(body));
        self
    }

    pub fn with_files(mut self, root: impl Into<String>) -> Self {
        self.files = Some(root.into());
        self
    }

    pub fn with_agents(mut self, parent: impl Into<String>) -> Self {
        self.agents = Some(parent.into());
        self
    }

    pub fn with_terminal(mut self, cwd: Option<String>) -> Self {
        self.terminal = Some(cwd);
        self
    }
}

enum Page {
    Files(Entity<files::Files>),
    Agents(Entity<agents::Agents>),
    /// The second is what opens a file the tab asks for; it lives as long as the tab.
    Review(Entity<review::Review>, #[allow(dead_code)] Subscription),
    New {
        input: Entity<ui::InputState>,
        _subscription: Subscription,
    },
    /// By name, so its live picture can be ended when it leaves.
    Phone(Entity<phone::Phone>),
    Mounted(AnyView),
}

/// How a sub-agent's tab is marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Running,
    Done,
    Failed,
}

pub struct Dock {
    registry: Registry,
    host: Arc<dyn Host>,
    layout: Layout,
    page: Mount<Page>,
    strip: ScrollHandle,
    launcher_scroll: ScrollHandle,
    scripts_scroll: ScrollHandle,
    focus: FocusHandle,
    scope: FocusHandle,
    agents_enabled: bool,
    terminal: Option<Entity<terminal::Terminal>>,
    documents: HashMap<Id, editor::Document>,
    files_state: std::rc::Rc<std::cell::RefCell<files::Bookmark>>,
    agents_recall: std::rc::Rc<std::cell::RefCell<agents::Recall>>,
    review_recall: std::rc::Rc<std::cell::RefCell<review::Recall>>,
    /// Each sub-agent seen running or ended, for the mark on its tab.
    marks: HashMap<String, Mark>,
    /// Closed tabs still folding away: what they looked like, and when.
    leaving: Vec<(u64, ui::Name, SharedString, usize)>,
    left: u64,
    _marks: Task<()>,
    /// Kept while there is no terminal yet, or after its tab is closed.
    terminal_zoom: i16,
    _watch: Option<Task<()>>,
    scripts: launcher::Scripts,
    addresses: addresses::Addresses,
}

impl Dock {
    pub fn new(
        host: Arc<dyn Host>,
        registry: Registry,
        surface: Surface,
        cx: &mut Context<Self>,
    ) -> Self {
        let events = host.events("agent_subagent");
        let marks = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this.update(cx, |dock, cx| dock.mark(&event, cx)).is_err() {
                    break;
                }
            }
        });
        Self::follow_icon_pack(host.clone(), cx);
        Self {
            registry,
            host,
            layout: Layout::new(surface),
            page: Mount::empty(),
            strip: ScrollHandle::new(),
            launcher_scroll: ScrollHandle::new(),
            scripts_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            scope: cx.focus_handle(),
            agents_enabled: true,
            terminal: None,
            documents: HashMap::new(),
            files_state: Default::default(),
            agents_recall: Default::default(),
            review_recall: Default::default(),
            marks: Default::default(),
            leaving: Vec::new(),
            left: 0,
            _marks: marks,
            terminal_zoom: 0,
            _watch: None,
            scripts: Default::default(),
            addresses: Default::default(),
        }
    }

    /// The file icons the person chose (Appearance → File icons).
    fn follow_icon_pack(host: Arc<dyn Host>, cx: &mut Context<Self>) {
        cx.spawn(async move |_, cx| {
            match host.call("get_app_settings", serde_json::json!({})).await {
                Ok(settings) => {
                    let id = settings["explorerIconPack"].as_str().unwrap_or_default().to_owned();
                    cx.update(|cx| ui::set_icon_pack(&id, cx));
                }
                Err(error) => eprintln!("the chosen file icons were not read: {error}"),
            }
        })
        .detach();
    }

    fn mark(&mut self, event: &serde_json::Value, cx: &mut Context<Self>) {
        let Some(agent) = event["agentId"].as_str() else {
            return;
        };
        let mark = match (event["type"].as_str(), event["status"].as_str()) {
            (Some("started"), _) => Mark::Running,
            (Some("finished"), Some("completed")) => Mark::Done,
            (Some("finished"), _) => Mark::Failed,
            _ => return,
        };
        self.marks.insert(agent.to_string(), mark);
        cx.notify();
    }

    /// The mark on a side chat's tab: working, finished unread, failed, or
    /// none once it has been read.
    pub fn set_chat_mark(&mut self, chat: &str, mark: Option<Mark>, cx: &mut Context<Self>) {
        let changed = match mark {
            Some(mark) => self.marks.insert(chat.to_owned(), mark) != Some(mark),
            None => self.marks.remove(chat).is_some(),
        };
        if changed {
            cx.notify();
        }
    }

    /// A side chat was renamed.
    pub fn set_chat_title(&mut self, chat: &str, title: &str, cx: &mut Context<Self>) {
        for (_, tab) in &mut self.layout.entries {
            if tab.kind == Kind::Chat && tab.key == chat && tab.title != title {
                tab.title = title.to_owned();
                cx.notify();
            }
        }
    }

    /// The mark on a sub-agent's tab.
    pub fn marked(&self, agent: &str) -> Option<Mark> {
        self.marks.get(agent).copied()
    }

    pub fn is_open(&self) -> bool {
        self.layout.open
    }
    pub fn expanded(&self) -> bool {
        self.layout.expanded
    }
    pub fn width_share(&self) -> f32 {
        self.layout.width
    }
    /// The share of the window the panel takes right now: its own width, or the
    /// expanded one. No resize edge is drawn while expanded.
    pub fn shown_share(&self) -> f32 {
        if self.expanded() {
            theme::DOCK_EXPANDED_SHARE
        } else {
            self.layout.width
        }
    }
    /// As the header's expand button does.
    pub fn set_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.layout.expanded = expanded && self.layout.open;
        cx.notify();
    }
    pub fn active(&self) -> Option<Id> {
        self.layout.active()
    }
    pub fn tabs(&self) -> impl Iterator<Item = &(Id, Tab)> {
        self.layout.visible()
    }
    pub fn snapshot(&self) -> Snapshot {
        self.layout.snapshot()
    }

    /// [`Dock::snapshot`] with the terminal's text size, which only the live
    /// panel knows.
    pub fn save(&self, cx: &App) -> Snapshot {
        let mut snapshot = self.layout.snapshot();
        snapshot.terminal_zoom = self
            .terminal
            .as_ref()
            .map_or(self.terminal_zoom, |t| t.read(cx).zoom());
        snapshot
    }

    pub fn restore(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        assert!(
            self.documents.is_empty(),
            "restore before opening editor tabs"
        );
        self.terminal_zoom = snapshot.terminal_zoom;
        self.layout.restore(snapshot, |k| self.registry.supports(k));
        self.release(cx);
    }

    /// The containing shell clamps this to the available space before applying it.
    pub fn set_width_share(&mut self, share: f32, cx: &mut Context<Self>) {
        if !self.expanded() && share > 0. && share < 1. {
            self.layout.width = share;
            cx.notify();
        }
    }

    pub fn set_surface(&mut self, surface: Surface, window: &mut Window, cx: &mut Context<Self>) {
        if surface != self.layout.surface {
            self.layout.surface = surface;
            if let Some(term) = &self.terminal {
                let add = self.registry.add_to_message.clone();
                term.update(cx, |t, cx| {
                    t.offer(add, surface == Surface::Chat);
                    cx.notify();
                });
            }
            if self.is_open() {
                self.layout.show();
                self.sync(window, cx);
            }
        }
    }

    pub fn set_parent(&mut self, parent: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.registry.agents.as_ref() == Some(&parent) {
            return;
        }
        self.registry.agents = Some(parent);
        self.registry.review_of = None;
        self.retitle(Kind::Review, "", Kind::Review.label(), cx);
        if self.layout.entries.iter().any(|(id, t)| {
            Some(*id) == self.active() && matches!(t.kind, Kind::Agents | Kind::Review)
        }) {
            self.page = Mount::empty();
            self.sync(window, cx);
        }
    }

    pub fn set_agents_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.agents_enabled = enabled;
        cx.notify();
    }

    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open() {
            self.hide(cx);
        } else {
            self.layout.show();
            self.sync(window, cx);
        }
    }

    pub fn hide(&mut self, cx: &mut Context<Self>) {
        self.layout.hide();
        self.release(cx);
    }

    pub fn files(&self) -> Option<Entity<files::Files>> {
        match self.page.current() {
            Some(Page::Files(f)) => Some(f.clone()),
            _ => None,
        }
    }

    pub fn set_project(&mut self, root: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.registry.files.as_ref() == Some(&root) {
            return;
        }
        self.files_state = Default::default();
        if self.registry.terminal.is_some() {
            self.registry.terminal = Some((!root.is_empty()).then(|| root.clone()));
        }
        self.registry.files = Some(root);
        if self.files().is_some() {
            self.page = Mount::empty();
            self.sync(window, cx);
        }
    }

    /// The terminal panel's state, made without starting a shell.
    fn shells(&mut self, cx: &mut Context<Self>) -> Option<Entity<terminal::Terminal>> {
        let cwd = self.registry.terminal.clone()?;
        let (host, zoom) = (self.host.clone(), self.terminal_zoom);
        let add = self.registry.add_to_message.clone();
        let chat_side = self.layout.surface == Surface::Chat;
        Some(
            self.terminal
                .get_or_insert_with(|| {
                    cx.new(|cx| {
                        let mut term = terminal::Terminal::empty(host, cwd, cx);
                        term.set_zoom(zoom);
                        term.offer(add, chat_side);
                        term
                    })
                })
                .clone(),
        )
    }

    /// A shell in `cwd`, started before the Terminal tab is shown so that the
    /// tab starts no spare one.
    pub fn terminal_at(
        &mut self,
        cwd: String,
        command: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(term) = self.shells(cx) else {
            return;
        };
        term.update(cx, |t, cx| t.start_at(cwd, "PowerShell", command, cx));
        self.open(Tab::panel(Kind::Terminal), window, cx);
    }

    /// Follow the engine's announcements while the panel is hidden or on
    /// another tab: a terminal the agent opens gets its tab and is shown. Call
    /// once, after making the dock.
    pub fn watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let opened = terminal::transport::Pty(self.host.clone()).agents();
        self._watch = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = opened.recv().await {
                let gone =
                    this.update_in(cx, |dock, window, cx| match serde_json::from_value(event) {
                        Ok(shell) => {
                            // Adopted first, so showing the panel starts no spare shell.
                            if let Some(term) = dock.shells(cx) {
                                term.update(cx, |t, cx| t.adopt(shell, cx));
                            }
                            dock.open(Tab::panel(Kind::Terminal), window, cx);
                        }
                        Err(error) => ui::toast(
                            window,
                            cx,
                            ui::Tone::Danger,
                            format!("Could not show the agent's terminal: {error}"),
                        ),
                    });
                if gone.is_err() {
                    break;
                }
            }
        }));
    }

    pub fn agents(&self) -> Option<Entity<agents::Agents>> {
        match self.page.current() {
            Some(Page::Agents(a)) => Some(a.clone()),
            _ => None,
        }
    }

    /// Opens Review at one changed file (a click on its card in the chat).
    pub fn review_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.turn_review(None, window, cx);
        self.open_review_at(path, window, cx)
    }

    pub fn review(&self) -> Option<Entity<review::Review>> {
        match self.page.current() {
            Some(Page::Review(view, _)) => Some(view.clone()),
            _ => None,
        }
    }

    pub fn terminal(&self) -> Option<Entity<terminal::Terminal>> {
        self.terminal.clone()
    }

    /// The running terminal tabs, for the message box's `@` menu.
    pub fn terminals(&self, cx: &App) -> Vec<terminal::OpenShell> {
        self.terminal
            .as_ref()
            .map(|t| t.read(cx).open_shells())
            .unwrap_or_default()
    }

    /// The last `lines` lines of one of them.
    pub fn terminal_lines(&self, id: &str, lines: usize, cx: &App) -> Option<String> {
        self.terminal.as_ref()?.read(cx).last_lines(id, lines)
    }

    /// What the page was doing for as long as it is looked at ends before the
    /// page goes: a view that was drawn can stay alive in the window for a
    /// frame or two after the panel let go of it.
    fn leave_page(&mut self, cx: &mut Context<Self>) {
        if let Some(Page::Phone(phone)) = self.page.current() {
            phone.update(cx, |phone, cx| phone.leave(cx));
        }
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        if let Some(term) = &self.terminal {
            term.update(cx, |t, _| t.suspend());
        }
        self.leave_page(cx);
        self.page = Mount::empty();
        self.strip = ScrollHandle::new();
        self.addresses.stop();
        cx.notify();
    }

    /// Open one sub-agent's own tab (the header indicator's row).
    pub fn open_agent(
        &mut self,
        parent: String,
        agent: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut tab = Tab::panel(Kind::Agent);
        tab.key = agent;
        tab.parent = Some(parent);
        tab.title = title;
        self.open(tab, window, cx)
    }

    /// Name an open tab after what it shows. Nothing happens if there is no
    /// such tab, or there is nothing to call it.
    pub fn retitle(&mut self, kind: Kind, key: &str, title: &str, cx: &mut Context<Self>) {
        let title = title.trim();
        if title.is_empty() {
            return;
        }
        for (_, tab) in &mut self.layout.entries {
            if tab.kind == kind && tab.key == key && tab.title != title {
                tab.title = title.to_owned();
                cx.notify();
            }
        }
    }

    /// Where the browser page `key` is now, kept with its tab.
    pub fn set_url(&mut self, key: &str, url: &str, cx: &mut Context<Self>) {
        for (_, tab) in &mut self.layout.entries {
            if tab.kind == Kind::Browser && tab.key == key && tab.url.as_deref() != Some(url) {
                tab.url = Some(url.to_owned());
                cx.notify();
            }
        }
    }

    pub fn open(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if tab.kind == Kind::File {
            return self.open_file(&tab.key, 1, 1, window, cx);
        }
        if !self.registry.supports(tab.kind) || !self.layout.insert(tab, None) {
            return false;
        }
        self.sync(window, cx);
        true
    }

    pub fn close(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.documents.contains_key(&id) {
            return self.close_file(id, window, cx);
        }
        if self
            .layout
            .entries
            .iter()
            .any(|(i, t)| *i == id && t.kind == Kind::Terminal)
        {
            if let Some(term) = &self.terminal {
                if term.read(cx).has_live() {
                    self.ask_to_stop(id, window, cx);
                    return;
                }
            }
            self.drop_terminal(cx);
        }
        self.close_now(id, window, cx);
    }

    /// A tab whose shells are all sitting at a prompt closes at once; one with
    /// something running is asked about, and the programs are named.
    fn ask_to_stop(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(term) = self.terminal.clone() else {
            return;
        };
        let pty = terminal::transport::Pty(self.host.clone());
        let ids = term.read(cx).live_ids();
        cx.spawn_in(window, async move |this, cx| {
            let mut names = Vec::new();
            let mut unknown = None;
            for shell in ids {
                match pty.running(shell).await {
                    Ok(running) => names.extend(running),
                    Err(e) => unknown = Some(e),
                }
            }
            let _ = this.update_in(cx, |dock, w, cx| {
                let message = match unknown {
                    Some(e) => format!(
                        "Could not check what is running: {e}. Closing the Terminal tab stops its processes."
                    ),
                    None if names.is_empty() => return dock.stop_all(id, w, cx),
                    None => format!("Closing the Terminal tab will also stop {}.", names.join(", ")),
                };
                let weak = cx.weak_entity();
                ui::confirm(
                    w,
                    cx,
                    ui::Confirm {
                        title: "Stop what this terminal is running?".into(),
                        message: message.into(),
                        action: "Close and stop".into(),
                        destructive: true,
                    },
                    move |w, cx| {
                        let _ = weak.update(cx, |dock, cx| dock.stop_all(id, w, cx));
                    },
                );
            });
        })
        .detach();
    }

    fn stop_all(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(term) = self.terminal.clone() else {
            return;
        };
        let pty = terminal::transport::Pty(self.host.clone());
        let ids = term.read(cx).live_ids();
        cx.spawn_in(window, async move |this, cx| {
            for shell in ids {
                if let Err(e) = pty.kill(shell).await {
                    let _ = this.update_in(cx, |_, w, cx| ui::toast(w, cx, ui::Tone::Danger, e));
                    return;
                }
            }
            let _ = this.update_in(cx, |dock, w, cx| {
                if dock.terminal.as_ref() == Some(&term) {
                    dock.drop_terminal(cx);
                    dock.close_now(id, w, cx);
                }
            });
        })
        .detach();
    }

    fn drop_terminal(&mut self, cx: &App) {
        if let Some(term) = self.terminal.take() {
            self.terminal_zoom = term.read(cx).zoom();
        }
    }

    /// The tab is gone at once; its pill folds and fades where it stood.
    fn fold_away(&mut self, id: Id, cx: &mut Context<Self>) {
        if theme::get(cx).reduce_motion {
            return;
        }
        let Some(tab) = self.tabs().find(|(i, _)| *i == id).map(|(_, tab)| tab.clone()) else {
            return;
        };
        let doc = self.documents.get(&id);
        let icon = doc.map_or(tab.kind.icon(), |d| d.icon);
        let place = self.tabs().position(|(i, _)| *i == id).unwrap_or(0);
        self.left += 1;
        let ghost = self.left;
        self.leaving.push((ghost, icon, tab.title.into(), place));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(theme::motion::EXIT).await;
            let _ = this.update(cx, |dock, cx| {
                dock.leaving.retain(|l| l.0 != ghost);
                cx.notify();
            });
        })
        .detach();
    }

    fn close_now(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .layout
            .entries
            .iter()
            .any(|(i, t)| *i == id && t.kind == Kind::Files)
        {
            self.files_state = Default::default();
        }
        let page = self
            .layout
            .entries
            .iter()
            .find(|(i, t)| *i == id && t.kind == Kind::Browser)
            .map(|(_, t)| t.key.clone());
        if let (Some(key), Some(browsing)) = (page, &self.registry.browsing) {
            (browsing.closed)(&key, cx);
        }
        self.fold_away(id, cx);
        let was_active = self.active() == Some(id);
        self.layout.close(id);
        self.sync(window, cx);
        if was_active && self.is_open() {
            self.focus.focus(window, cx);
        }
    }

    pub fn select(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        self.layout.select(id);
        self.sync(window, cx);
        if self.active() == Some(id) {
            self.focus.focus(window, cx);
        }
    }

    /// Call from the shell's key handler too, so Ctrl+T works with the dock hidden.
    pub fn shortcut(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mods = event.keystroke.modifiers;
        if event.keystroke.key == "tab" && !mods.control && !mods.platform && !mods.alt {
            if mods.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            cx.stop_propagation();
            return;
        }
        if !(mods.control || mods.platform) || mods.shift || mods.alt {
            return;
        }
        match event.keystroke.key.as_str() {
            "t" => {
                self.open(Tab::panel(Kind::New), window, cx);
            }
            "w" if self.scope.contains_focused(window, cx) => {
                if let Some(id) = self.active() {
                    self.close(id, window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = self.active() else {
            self.release(cx);
            return;
        };
        if !self.page.holds(active) {
            self.leave_page(cx);
        }
        let Some((index, (_, tab))) = self
            .layout
            .visible()
            .enumerate()
            .find(|(_, (id, _))| *id == active)
        else {
            return;
        };
        self.strip.scroll_to_item(index);
        // The Files tree shows the file the person is on when it is next seen.
        if tab.kind == Kind::File {
            self.files_state.borrow_mut().reveal = Some(tab.key.clone());
        }
        if tab.kind != Kind::Terminal {
            if let Some(term) = &self.terminal {
                term.update(cx, |t, _| t.suspend());
            }
        }
        if tab.kind == Kind::New {
            self.read_scripts(active, cx);
            self.follow_addresses(cx);
        } else {
            self.addresses.stop();
        }
        let Some((_, (_, tab))) = self
            .layout
            .visible()
            .enumerate()
            .find(|(_, (id, _))| *id == active)
        else {
            return;
        };
        let pending = self
            .documents
            .get_mut(&active)
            .and_then(|d| d.pending.take());
        let shells = (tab.kind == Kind::Terminal).then(|| ()).and_then(|()| {
            self.registry
                .terminal
                .clone()
                .map(|cwd| (cwd, self.terminal_zoom))
        });
        let search = if self.browsing() {
            "Search, enter a URL, or open a panel"
        } else {
            "Open a panel"
        };
        let documents = &self.documents;
        let recall = self.agents_recall.clone();
        let reviewed = self.review_recall.clone();
        let terminal = &mut self.terminal;
        let owner = cx.weak_entity();
        let registry = &self.registry;
        let host = &self.host;
        let chat_side = self.layout.surface == Surface::Chat;
        self.page.sync(Some(active), |_| {
            if tab.kind == Kind::New {
                let input = cx.new(|cx| ui::InputState::new(window, cx).placeholder(search));
                let subscription =
                    cx.subscribe_in(&input, window, move |dock, _, event, window, cx| {
                        if dock.active() != Some(active) {
                            return;
                        }
                        match event {
                            ui::InputEvent::Change => cx.notify(),
                            ui::InputEvent::PressEnter { .. } => dock.submit(window, cx),
                            _ => {}
                        }
                    });
                input.focus_handle(cx).focus(window, cx);
                Page::New {
                    input,
                    _subscription: subscription,
                }
            } else if tab.kind == Kind::Session {
                Page::Mounted(
                    cx.new(|cx| details::Session::new(host.clone(), tab.key.clone(), cx))
                        .into(),
                )
            } else if tab.kind == Kind::Project {
                Page::Mounted(
                    cx.new(|cx| {
                        details::Project::new(
                            host.clone(),
                            tab.key.clone(),
                            registry.open_chat.clone(),
                            cx,
                        )
                    })
                    .into(),
                )
            } else if let (Kind::Files, Some(root)) = (tab.kind, &registry.files) {
                Page::Files(cx.new(|cx| {
                    files::Files::new(
                        host.clone(),
                        root.clone(),
                        owner,
                        self.files_state.clone(),
                        registry.editor.is_some(),
                        registry.terminal.is_some(),
                        window,
                        cx,
                    )
                }))
            } else if let (Kind::Review, Some(chat)) = (tab.kind, &registry.agents) {
                let (chat, root) = match &registry.review_of {
                    Some((chat, root)) => (chat.clone(), Some(root.clone())),
                    None => (chat.clone(), registry.files.clone()),
                };
                let view = cx.new(|cx| {
                    review::Review::new(host.clone(), chat, root, reviewed, cx)
                });
                let opened = cx.subscribe_in(
                    &view,
                    window,
                    |dock, _, file: &review::OpenFile, window, cx| {
                        dock.open_file(&file.path, file.line, 1, window, cx);
                    },
                );
                Page::Review(view, opened)
            } else if let (Kind::Agents | Kind::Agent, Some(parent)) = (tab.kind, &registry.agents)
            {
                let parent = tab.parent.clone().unwrap_or_else(|| parent.clone());
                let child = (tab.kind == Kind::Agent).then(|| tab.key.clone());
                Page::Agents(cx.new(|cx| {
                    agents::Agents::new(host.clone(), parent, child, owner, recall, window, cx)
                }))
            } else if let (true, Some(editor)) = (documents.contains_key(&active), &registry.editor)
            {
                Page::Mounted(match pending {
                    Some((line, column)) => editor.open(&tab.key, line, column, window, cx),
                    None => editor.view(&tab.key, window, cx),
                })
            } else if let Some((cwd, zoom)) = shells {
                let term = terminal.get_or_insert_with(|| {
                    cx.new(|cx| {
                        let mut term = terminal::Terminal::new(host.clone(), cwd, cx);
                        term.set_zoom(zoom);
                        term
                    })
                });
                term.update(cx, |t, cx| {
                    t.offer(registry.add_to_message.clone(), chat_side);
                    t.resume(cx);
                    t.focus(window, cx);
                });
                Page::Mounted(term.clone().into())
            } else if let (Kind::Chat, Some(body)) = (tab.kind, &registry.chat_body) {
                Page::Mounted(body(tab, window, cx))
            } else if let (Kind::Phone, Some(hooks)) = (tab.kind, &registry.phone) {
                Page::Phone(cx.new(|cx| phone::Phone::new(host.clone(), hooks.clone(), window, cx)))
            } else {
                Page::Mounted(registry.factories[&tab.kind](
                    tab,
                    Arc::clone(host),
                    window,
                    cx,
                ))
            }
        });
        cx.notify();
    }
}

impl Render for Dock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let base = div()
            .flex()
            .flex_col()
            .overflow_hidden()
            .min_w_0()
            .min_h_0();
        if !self.is_open() {
            return base;
        }
        let base = base
            .size_full()
            .track_focus(&self.scope)
            .font_family(t.ui_font.clone())
            .bg(t.color.rail)
            .text_color(t.color.text)
            .text_role(Role::Name, cx)
            .on_key_down(cx.listener(Self::shortcut));
        let header = self.header(window, cx);
        let content = match self.page.current() {
            Some(Page::New { input, .. }) => fill(
                "launcher-bar",
                self.launcher(input, cx),
                &self.launcher_scroll,
            )
            .size_full()
            .into_any_element(),
            Some(Page::Mounted(view)) => view.clone().into_any_element(),
            Some(Page::Phone(view)) => view.clone().into_any_element(),
            Some(Page::Agents(view)) => view.clone().into_any_element(),
            Some(Page::Review(view, _)) => view.clone().into_any_element(),
            Some(Page::Files(view)) => view.clone().into_any_element(),
            None => div().into_any_element(),
        };
        base.child(header)
            .child(div().flex_1().min_h_0().overflow_hidden().child(content))
    }
}
