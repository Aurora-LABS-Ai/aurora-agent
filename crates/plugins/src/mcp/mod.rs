//! MCP servers: what the pane holds, and every engine call it makes.

mod editor;
mod list;
mod server;

use std::collections::{HashMap, HashSet};

use aurora_ui as ui;
use gpui_kit::*;

use crate::commands::{self, Action};
use crate::model::Server;
use crate::page::PluginsPage;
use crate::secrets;

pub(crate) use editor::Editor;

pub(crate) struct McpState {
    pub servers: Vec<Server>,
    pub loaded: bool,
    pub loading: bool,
    /// Why the list could not be read.
    pub error: Option<String>,
    /// Why the last action on a server failed, by server id.
    pub failures: HashMap<String, String>,
    pub busy: HashSet<String>,
    pub config_path: Option<String>,
    /// The server a person chose; without one, the first that is on is shown.
    pub open: Option<String>,
    /// The right side offers new servers instead of showing one.
    pub adding: bool,
    /// Which group each server stands in (on or not), kept while the page is
    /// open: a switch pressed does not take its row from under the pointer.
    pub placed: HashMap<String, bool>,
    pub query: Entity<ui::InputState>,
    pub tool_query: Entity<ui::InputState>,
    pub editor: Option<Editor>,
}

fn input(
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<PluginsPage>,
) -> Entity<ui::InputState> {
    let state = cx.new(|cx| ui::InputState::new(window, cx).placeholder(placeholder));
    cx.observe(&state, |_, _, cx| cx.notify()).detach();
    state
}

impl McpState {
    pub fn new(window: &mut Window, cx: &mut Context<PluginsPage>) -> Self {
        Self {
            servers: Vec::new(),
            loaded: false,
            loading: false,
            error: None,
            failures: HashMap::new(),
            busy: HashSet::new(),
            config_path: None,
            open: None,
            adding: false,
            placed: HashMap::new(),
            query: input("Search servers or tools…", window, cx),
            tool_query: input("Filter tools…", window, cx),
            editor: None,
        }
    }

    pub fn server(&self, id: &str) -> Option<&Server> {
        self.servers.iter().find(|s| s.config.id == id)
    }

    /// The server on the right: the chosen one, else the first that is on, else
    /// the first.
    pub fn current(&self) -> Option<&Server> {
        self.open
            .as_deref()
            .and_then(|id| self.server(id))
            .or_else(|| self.servers.iter().find(|s| s.config.enabled))
            .or_else(|| self.servers.first())
    }

    /// An edit belongs to its server's page; leaving the page drops it.
    pub fn close_edit(&mut self) {
        if self.editor.as_ref().is_some_and(|e| e.target.is_some()) {
            self.editor = None;
        }
    }
}

impl PluginsPage {
    pub(crate) fn open_server(&mut self, id: &str, cx: &mut Context<Self>) {
        self.tab = crate::Tab::Mcp;
        self.mcp.open = Some(id.to_string());
        self.mcp.adding = false;
        self.mcp.editor = None;
        cx.notify();
    }

    fn take_servers(&mut self, servers: Vec<Server>, cx: &mut Context<Self>) {
        self.mcp.servers = servers;
        self.mcp.loaded = true;
        self.mcp.error = None;
        if let Some(open) = &self.mcp.open {
            if self.mcp.server(open).is_none() {
                self.mcp.open = None;
                self.mcp.close_edit();
            }
        }
        cx.notify();
    }

    /// The engine pushes the whole list whenever anything about it changes.
    pub(crate) fn watch_servers(&mut self, cx: &mut Context<Self>) {
        let events = self.host.events(commands::SERVERS_CHANGED);
        cx.spawn(async move |this, cx| {
            while let Ok(payload) = events.recv().await {
                let kept = this.update(cx, |this, cx| match commands::servers_from(payload) {
                    Ok(servers) => this.take_servers(servers, cx),
                    Err(error) => {
                        this.mcp.error = Some(error);
                        cx.notify();
                    }
                });
                if kept.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// `reread` reads the config files again (Refresh).
    pub(crate) fn load_servers(&mut self, reread: bool, cx: &mut Context<Self>) {
        // Reading the files again may start servers, which is a change: while
        // changes are refused, Refresh only asks for the list.
        let reread = reread && self.look_only.is_none();
        self.mcp.loading = true;
        let host = self.host.clone();
        cx.spawn(async move |this, cx| {
            let listed = commands::list_servers(host.clone(), reread).await;
            let path = commands::config_path(host).await;
            this.update(cx, |this, cx| {
                this.mcp.loading = false;
                this.mcp.config_path = path.ok();
                match listed {
                    Ok(servers) => this.take_servers(servers, cx),
                    Err(error) => {
                        this.mcp.error = Some(format!("Could not read the servers: {error}"));
                        this.mcp.loaded = true;
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn send_workspace(&mut self, cx: &mut Context<Self>) {
        let host = self.host.clone();
        let root = self.workspace.clone();
        cx.spawn(async move |this, cx| {
            let answer = commands::set_workspace(host, root).await;
            this.update(cx, |this, cx| match answer {
                Ok(servers) => this.take_servers(servers, cx),
                Err(error) => {
                    this.mcp.error = Some(format!("Could not load this project's servers: {error}"));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Do one thing to one server, then read the list again. A refusal stays
    /// under the server with its reason.
    pub(crate) fn act(&mut self, id: String, action: Action, cx: &mut Context<Self>) {
        if !self.mcp.busy.insert(id.clone()) {
            return;
        }
        self.mcp.failures.remove(&id);
        let verb = action.verb();
        let host = self.host.clone();
        cx.spawn(async move |this, cx| {
            let done = commands::act(host.clone(), id.clone(), action).await;
            let listed = commands::list_servers(host, false).await;
            this.update(cx, |this, cx| {
                this.mcp.busy.remove(&id);
                if let Err(error) = done {
                    let error = match this.mcp.server(&id) {
                        Some(server) => secrets::scrub(&error, &server.config),
                        None => error,
                    };
                    this.mcp
                        .failures
                        .insert(id.clone(), format!("Could not {verb} this server: {error}"));
                    // The reason stands on the server's own side.
                    if this.mcp.editor.is_none() {
                        this.mcp.adding = false;
                        this.mcp.open = Some(id.clone());
                    }
                }
                match listed {
                    Ok(servers) => this.take_servers(servers, cx),
                    Err(error) => this.mcp.error = Some(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn ask_remove(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server) = self.mcp.server(&id) else {
            return;
        };
        let name = server.config.name.clone();
        let page = cx.entity();
        ui::confirm(
            window,
            cx,
            ui::Confirm {
                title: format!("Remove {name}?").into(),
                message: "It stops, and its setup and keys here are deleted.".into(),
                action: "Remove server".into(),
                destructive: true,
            },
            move |_, cx| {
                page.update(cx, |page, cx| page.act(id.clone(), Action::Remove, cx));
            },
        );
    }
}
