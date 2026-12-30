//! The chosen server: its tools, how it runs and what it runs.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;

use crate::commands::Action;
use crate::model::{self, Offered, Scope, Server, Status, Transport};
use crate::page::{PluginsPage, Sheet};
use crate::{parts, secrets};

impl PluginsPage {
    pub(crate) fn server_sheet(&mut self, window: &Window, cx: &mut Context<Self>) -> Sheet {
        let server = if self.mcp.adding { None } else { self.mcp.current().cloned() };
        let Some(server) = server else {
            if !self.mcp.loaded {
                return Sheet {
                    title: "MCP servers".into(),
                    words: "Reading the servers…".into(),
                    controls: None,
                    main: Vec::new(),
                    side: Vec::new(),
                    width: theme::WALL_WIDTH,
                };
            }
            // Nothing to show yet: what can be added is the useful thing.
            return self.add_sheet(window, cx);
        };
        let mut main = Vec::new();
        if let Some(error) = &self.mcp.error {
            main.push(ui::inline_error(error.clone(), cx).into_any_element());
        }
        main.extend(self.server_problems(&server, cx));
        let editing = self.mcp.editor.is_some();
        let mut side = Vec::new();
        if editing {
            main.push(self.editor_block(cx));
        } else {
            main.push(self.tools_block(&server, cx));
            if !server.resources.is_empty() {
                let mut section = ui::section("Resources");
                for resource in &server.resources {
                    section = section.row(offered(resource));
                }
                main.push(section.into_any_element());
            }
            side.push(self.runtime_block(&server, cx));
            side.push(self.connection_block(&server, cx));
        }
        let config = &server.config;
        let mut words = vec![config.transport.summary().to_string(), server.state_word().into()];
        if config.scope == Scope::Project {
            words.push("This project only".into());
        }
        if !server.tools.is_empty() {
            words.push(server.tool_count());
        }
        Sheet {
            title: config.name.clone().into(),
            words: words.join(" · "),
            controls: Some(self.server_controls(&server, cx)),
            main,
            side,
            // A form is one column; the tools have their facts beside them.
            width: if editing { theme::COLUMN_WIDTH } else { theme::WALL_WIDTH },
        }
    }

    fn server_controls(&mut self, server: &Server, cx: &mut Context<Self>) -> AnyElement {
        let config = &server.config;
        let id = config.id.clone();
        let busy = self.mcp.busy.contains(&id);
        let mut controls = parts::controls(cx);
        let button = |key: &'static str, label: &'static str, action: Action, cx: &mut Context<Self>| {
            let id = id.clone();
            ui::button(key, label, ui::ButtonKind::Secondary, cx)
                .disabled(busy)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.act(id.clone(), action.clone(), cx)
                }))
        };
        if config.enabled {
            if server.connected() {
                controls = controls
                    .child(button("restart", "Restart", Action::Restart, cx))
                    .child(button("disconnect", "Disconnect", Action::Disconnect, cx));
            } else {
                let connecting = server.status == Status::Connecting;
                controls = controls
                    .child(button("connect", "Connect", Action::Connect, cx).loading(connecting));
            }
        }
        let edit = id.clone();
        let remove = id.clone();
        let size = theme::get(cx).control.md;
        controls = controls
            .child(
                ui::icon_button("edit", ui::Name::Pencil, "Edit this server", size, cx)
                    .disabled(self.mcp.editor.is_some())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start_edit(&edit, window, cx)
                    })),
            )
            .child(
                ui::icon_button("remove", ui::Name::Trash, "Remove this server", size, cx)
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.ask_remove(remove.clone(), window, cx)
                    })),
            );
        let page = cx.entity();
        let toggled = id.clone();
        controls
            .child(
                ui::switch("enable-server", config.enabled, format!("Enable {}", config.name))
                    .disabled(busy)
                    .on_change(move |on, _, cx| {
                        page.update(cx, |page, cx| {
                            page.act(toggled.clone(), Action::Enable(on), cx)
                        });
                    }),
            )
            .into_any_element()
    }

    /// What is wrong with it, if anything.
    fn server_problems(&mut self, server: &Server, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let config = &server.config;
        let mut problems = Vec::new();
        let issue = model::issues(&self.mcp.servers).remove(&config.id);
        if let Some(issue) = issue.filter(|i| i.kind != model::IssueKind::Error) {
            let color = theme::get(cx).color.warning;
            problems.push(
                div()
                    .text_role(Role::Help, cx)
                    .text_color(color)
                    .child(issue.message)
                    .into_any_element(),
            );
        }
        if let Some(failure) = self.mcp.failures.get(&config.id).cloned() {
            problems.push(ui::inline_error(failure, cx).into_any_element());
        }
        let error = server
            .error
            .as_deref()
            .filter(|_| config.enabled)
            .map(|e| secrets::scrub(e, config))
            .and_then(|e| model::split_error(&e));
        if let Some((message, output)) = error {
            problems.push(ui::inline_error(message, cx).into_any_element());
            if let Some(output) = output {
                let copy = output.clone();
                let gap = theme::get(cx).space.s2;
                problems.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap(gap)
                        .child(parts::code("server-output", output, cx))
                        .child(
                            div().flex().child(
                                ui::button("copy-output", "Copy output", ui::ButtonKind::Ghost, cx)
                                    .on_click(move |_, window, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                        ui::toast(window, cx, ui::Tone::Success, "Output copied");
                                    }),
                            ),
                        )
                        .into_any_element(),
                );
            }
        }
        problems
    }

    fn tools_block(&mut self, server: &Server, cx: &mut Context<Self>) -> AnyElement {
        let mut section = ui::section("Tools");
        if server.tools.len() >= 5 {
            section = section.badge(parts::search_box(&self.mcp.tool_query));
        }
        if server.tools.is_empty() {
            let id = server.config.id.clone();
            let busy = self.mcp.busy.contains(&id) || server.status == Status::Connecting;
            let (title, why, action) = if server.connected() {
                ("No tools", "This server is connected and offers no tools.", None)
            } else if server.config.enabled {
                (
                    "Not connected",
                    "Connect it to see the tools it gives the agent.",
                    Some(("Connect", Action::Connect)),
                )
            } else {
                (
                    "This server is off",
                    "The agent does not see it. Turn it on to use its tools.",
                    Some(("Turn on", Action::Enable(true))),
                )
            };
            let action = action.map(|(label, action)| {
                ui::button("start-server", label, ui::ButtonKind::Secondary, cx)
                    .loading(busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.act(id.clone(), action.clone(), cx)
                    }))
                    .into_any_element()
            });
            return section
                .row(ui::empty_state(title, why, action, cx))
                .into_any_element();
        }
        let query = if server.tools.len() >= 5 {
            self.mcp.tool_query.read(cx).value().trim().to_lowercase()
        } else {
            String::new()
        };
        let shown: Vec<&Offered> = server
            .tools
            .iter()
            .filter(|tool| {
                tool.name.to_lowercase().contains(&query)
                    || tool
                        .description
                        .as_deref()
                        .is_some_and(|d| d.to_lowercase().contains(&query))
            })
            .collect();
        if shown.is_empty() {
            return section
                .row(ui::empty_state("No tool matches", "Change the filter.", None, cx))
                .into_any_element();
        }
        for tool in shown {
            section = section.row(offered(tool));
        }
        section.into_any_element()
    }

    fn connection_block(&mut self, server: &Server, cx: &mut Context<Self>) -> AnyElement {
        let config = &server.config;
        let mut section = ui::section("Connection").description("Key and header values are never shown.");
        let endpoint = secrets::endpoint(config);
        let label = if config.transport == Transport::Stdio {
            "Command"
        } else {
            "Address"
        };
        section = section.row(
            ui::row(label).below(parts::code("server-endpoint", endpoint, cx)),
        );
        if let Some(source) = config.source.clone() {
            let project = config.scope == Scope::Project;
            let mut row = ui::row(if project { "Project config" } else { "Config file" })
                .below(parts::code("server-source", source, cx));
            if project {
                row = row.hint(
                    "On or off counts for you, in this project only.",
                );
            }
            section = section.row(row);
        }
        for (label, pairs, separator) in [
            ("Environment", &config.env, " = "),
            ("Headers", &config.headers, ": "),
        ] {
            if pairs.is_empty() {
                continue;
            }
            let lines: Vec<String> = pairs
                .keys()
                .map(|k| format!("{k}{separator}{}", secrets::MASK))
                .collect();
            section = section.row(
                ui::row(format!("{label} ({})", pairs.len()))
                    .below(parts::code(label, lines.join("\n"), cx)),
            );
        }
        section.into_any_element()
    }

    fn runtime_block(&mut self, server: &Server, cx: &mut Context<Self>) -> AnyElement {
        let config = server.config.clone();
        let busy = self.mcp.busy.contains(&config.id);
        let page = cx.entity();
        let set = |key: &'static str, on: bool, name: &'static str, auto_start: bool| {
            let page = page.clone();
            let config = config.clone();
            ui::switch(key, on, name)
                .disabled(busy)
                .on_change(move |on, _, cx| {
                    let mut config = config.clone();
                    if auto_start {
                        config.auto_start = on;
                    } else {
                        config.auto_approve = on;
                    }
                    let id = config.id.clone();
                    page.update(cx, |page, cx| {
                        page.act(id, Action::Update(Box::new(config)), cx)
                    });
                })
        };
        ui::section("Runtime")
            .row(
                ui::row("Start with Aurora")
                    .hint("Connect by itself when Aurora opens.")
                    .control(set("auto-start", config.auto_start, "Start with Aurora", true)),
            )
            .row(
                ui::row("Auto-approve")
                    .hint("Run this server's tools without asking first.")
                    .control(set(
                        "auto-approve",
                        config.auto_approve,
                        "Auto-approve this server's tools",
                        false,
                    )),
            )
            .into_any_element()
    }
}

fn offered(item: &Offered) -> ui::Row {
    let row = ui::row(item.name.clone());
    match &item.description {
        Some(description) if !description.is_empty() => row.hint(description.clone()),
        _ => row,
    }
}
