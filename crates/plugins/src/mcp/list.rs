//! The servers on the left, and the side that offers new ones.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::*;

use crate::commands::Action;
use crate::directory::{DIRECTORY, GROUPS};
use crate::model::{self, Server, Status};
use crate::page::{PluginsPage, Sheet};
use crate::parts::{self, Pick};

impl PluginsPage {
    pub(crate) fn servers_list(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.mcp.servers.is_empty() {
            let words = if self.mcp.loaded { "No servers yet." } else { "Reading the servers…" };
            return vec![div().px(theme::get(cx).space.s2h).child(parts::note(words, cx)).into_any_element()];
        }
        for server in &self.mcp.servers {
            let config = &server.config;
            self.mcp.placed.entry(config.id.clone()).or_insert(config.enabled);
        }
        let issues = model::issues(&self.mcp.servers);
        let query = self.mcp.query.read(cx).value().to_string();
        let chosen = (!self.mcp.adding)
            .then(|| self.mcp.current().map(|s| s.config.id.clone()))
            .flatten();
        let mut on = Vec::new();
        let mut off = Vec::new();
        for server in self.mcp.servers.iter().filter(|s| s.matches(&query)) {
            let first = self.mcp.placed.get(&server.config.id).copied().unwrap_or(false);
            if first { &mut on } else { &mut off }.push(server.clone());
        }
        if on.is_empty() && off.is_empty() {
            return vec![div()
                .px(theme::get(cx).space.s2h)
                .child(parts::note("No server or tool matches.", cx))
                .into_any_element()];
        }
        let mut at = 0;
        let mut groups = Vec::new();
        for (name, servers) in [("On", on), ("Off", off)] {
            if servers.is_empty() {
                continue;
            }
            let rows = servers
                .iter()
                .map(|server| {
                    let issue = issues.get(&server.config.id);
                    let row = self.server_line(at, server, issue, chosen.as_deref(), cx);
                    at += 1;
                    row
                })
                .collect();
            groups.push(parts::group(name, rows, cx));
        }
        groups
    }

    fn server_line(
        &self,
        at: usize,
        server: &Server,
        issue: Option<&model::Issue>,
        chosen: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let config = &server.config;
        let color = theme::get(cx).color;
        let failed = issue.is_some_and(|i| i.kind == model::IssueKind::Error)
            || self.mcp.failures.contains_key(&config.id);
        // Only what a person would act on is said here.
        let (dot, side) = match (config.enabled, server.status) {
            (false, _) => (color.border_strong, None),
            (true, _) if failed => (color.removed, Some(("Problem".to_string(), color.removed))),
            (true, Status::Connected) => (color.added, Some((server.tool_count(), color.text_subtle))),
            (true, Status::Connecting) => (color.accent, Some(("Connecting…".into(), color.text_subtle))),
            (true, _) => (color.text_subtle, Some(("Not connected".into(), color.text_subtle))),
        };
        let page = cx.entity();
        let (toggled, opened) = (config.id.clone(), config.id.clone());
        let switch = ui::switch(("enable", at), config.enabled, format!("Enable {}", config.name))
            .disabled(self.mcp.busy.contains(&config.id))
            .on_change(move |on, _, cx| {
                page.update(cx, |page, cx| page.act(toggled.clone(), Action::Enable(on), cx));
            });
        Pick {
            id: ("open", at).into(),
            chosen: chosen == Some(config.id.as_str()),
            name: config.name.clone().into(),
            under: None,
            dot: Some(dot),
            side: side.map(|(words, ink)| (words.into(), ink)),
            quiet: !config.enabled,
            control: Some(switch.into_any_element()),
        }
        .row(cx)
        .on_click(cx.listener(move |this, _, _, cx| this.open_server(&opened, cx)))
        .into_any_element()
    }

    /// Offer new servers on the right.
    pub(crate) fn show_add(&mut self, cx: &mut Context<Self>) {
        self.tab = crate::Tab::Mcp;
        self.mcp.adding = true;
        self.mcp.editor = None;
        cx.notify();
    }

    /// The ready-made servers, or the form once one is picked.
    pub(crate) fn add_sheet(&mut self, window: &Window, cx: &mut Context<Self>) -> Sheet {
        let mut main = Vec::new();
        if let Some(error) = &self.mcp.error {
            main.push(ui::inline_error(error.clone(), cx).into_any_element());
        }
        if self.mcp.editor.is_some() {
            main.push(self.editor_block(cx));
            return Sheet {
                title: "Add a server".into(),
                words: "Aurora connects to it and offers its tools to the agent.".into(),
                controls: None,
                main,
                side: Vec::new(),
                width: theme::COLUMN_WIDTH,
            };
        }
        let columns = if window.viewport_size().width >= theme::WINDOW_WIDTH { 3 } else { 2 };
        for group in GROUPS {
            main.push(self.directory_group(group, columns, cx));
        }
        if let Some(path) = self.mcp.config_path.clone() {
            let copy = path.clone();
            main.push(
                parts::controls(cx)
                    .child(
                        parts::note(
                            format!("Servers for all projects are kept in {}", ui::path_words(&path)),
                            cx,
                        )
                        // A long path wraps in the room there is.
                        .max_w_full()
                        .min_w_0(),
                    )
                    .child(
                        ui::button("copy-config", "Copy path", ui::ButtonKind::Ghost, cx).on_click(
                            move |_, window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                ui::toast(window, cx, ui::Tone::Success, "Path copied");
                            },
                        ),
                    )
                    .into_any_element(),
            );
        }
        let by_hand = ui::button("add-by-hand", "Set up by hand", ui::ButtonKind::Primary, cx)
            .on_click(cx.listener(|this, _, window, cx| this.start_add(None, window, cx)));
        Sheet {
            title: "Add a server".into(),
            words: "Pick a ready-made one, or set up your own command, address or JSON.".into(),
            controls: Some(by_hand.into_any_element()),
            main,
            side: Vec::new(),
            width: theme::WALL_WIDTH,
        }
    }

    fn directory_group(&self, group: &'static str, columns: u16, cx: &mut Context<Self>) -> AnyElement {
        let entries: Vec<_> = DIRECTORY.iter().enumerate().filter(|(_, e)| e.group == group).collect();
        let cards: Vec<_> = entries
            .into_iter()
            .map(|(at, entry)| {
                let installed = entry.installed(self.mcp.servers.iter().map(|s| &s.config));
                let control = if installed {
                    ui::badge("Added", ui::Tone::Success, cx).into_any_element()
                } else {
                    ui::button(("add-entry", at), "Add", ui::ButtonKind::Secondary, cx)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.start_add(Some(&DIRECTORY[at]), window, cx)
                        }))
                        .into_any_element()
                };
                let t = theme::get(cx);
                ui::card(cx).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space.s3)
                        .h_full()
                        .px(t.space.s4)
                        .py(t.space.s3)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(div().truncate().text_role(Role::Strong, cx).child(entry.name))
                                .child(parts::note(entry.blurb, cx)),
                        )
                        .child(div().flex_none().child(control)),
                )
            })
            .collect();
        let t = theme::get(cx);
        div()
            .flex()
            .flex_col()
            .gap(t.space.s3)
            .child(div().text_role(Role::Group, cx).child(group))
            .child(div().grid().grid_cols(columns).gap(t.space.s3).children(cards))
            .into_any_element()
    }
}
