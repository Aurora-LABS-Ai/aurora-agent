//! Adding a server by hand or from the directory, and editing a saved one.

use std::time::Duration;

use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;

use crate::commands::{self, Action};
use crate::directory::Entry;
use crate::form::{self, Typed};
use crate::model::{CommandCheck, Scope, ServerConfig, Transport};
use crate::page::PluginsPage;
use crate::{parts, secrets};

/// How long typing must rest before the command is looked for.
const CHECK_AFTER: Duration = Duration::from_millis(350); // theme-exempt: typing pause, not motion

pub(crate) struct Editor {
    /// The server being edited; `None` while adding.
    pub target: Option<String>,
    name: Entity<ui::InputState>,
    command: Entity<ui::InputState>,
    args: Entity<ui::InputState>,
    url: Entity<ui::InputState>,
    env: Entity<ui::TextareaState>,
    headers: Entity<ui::TextareaState>,
    json: Entity<ui::TextareaState>,
    transport: Transport,
    raw_json: bool,
    scope: Scope,
    auto_start: bool,
    auto_approve: bool,
    /// What a directory entry says still has to be filled in.
    note: Option<String>,
    error: Option<String>,
    check: Option<(String, CommandCheck)>,
    checking: Option<Task<()>>,
    saving: bool,
}

fn line(
    value: &str,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<PluginsPage>,
) -> Entity<ui::InputState> {
    let value = value.to_string();
    let state = cx.new(|cx| {
        ui::InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    });
    cx.observe(&state, |_, _, cx| cx.notify()).detach();
    state
}

fn area(
    value: &str,
    placeholder: &'static str,
    rows: usize,
    window: &mut Window,
    cx: &mut Context<PluginsPage>,
) -> Entity<ui::TextareaState> {
    let value = value.to_string();
    let state = cx.new(|cx| {
        ui::TextareaState::new(window, cx)
            .rows(rows)
            .placeholder(placeholder)
            .default_value(value)
    });
    cx.observe(&state, |_, _, cx| cx.notify()).detach();
    state
}

impl Editor {
    fn new(typed: Typed, window: &mut Window, cx: &mut Context<PluginsPage>) -> Self {
        let command = line(&typed.command, "npx, uvx, node, python…", window, cx);
        cx.subscribe(&command, |this, _, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::Change) {
                this.check_command(cx);
            }
        })
        .detach();
        Self {
            target: None,
            name: line(&typed.name, "My MCP server", window, cx),
            command,
            args: line(&typed.args, "-y @modelcontextprotocol/server-git", window, cx),
            url: line(&typed.url, "https://example.com/api/mcp", window, cx),
            env: area(&typed.env, "API_KEY=your-key", 3, window, cx),
            headers: area(&typed.headers, "Authorization=Bearer token", 3, window, cx),
            json: area(
                "",
                "{ \"mcpServers\": { \"my-server\": { \"command\": \"npx\", \"args\": [] } } }",
                9,
                window,
                cx,
            ),
            transport: typed.transport,
            raw_json: false,
            scope: Scope::Global,
            auto_start: false,
            auto_approve: true,
            note: None,
            error: None,
            check: None,
            checking: None,
            saving: false,
        }
    }

    fn typed(&self, cx: &App) -> Typed {
        let text = |state: &Entity<ui::InputState>| state.read(cx).value().to_string();
        let long = |state: &Entity<ui::TextareaState>| state.read(cx).value().to_string();
        Typed {
            name: text(&self.name),
            transport: self.transport,
            command: text(&self.command),
            args: text(&self.args),
            url: text(&self.url),
            env: long(&self.env),
            headers: long(&self.headers),
        }
    }
}

impl PluginsPage {
    pub(crate) fn start_add(
        &mut self,
        entry: Option<&Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed = entry.map(Entry::typed).unwrap_or_default();
        let mut editor = Editor::new(typed, window, cx);
        editor.note = entry.map(Entry::note);
        self.mcp.editor = Some(editor);
        self.mcp.open = None;
        self.mcp.adding = true;
        self.tab = crate::Tab::Mcp;
        self.check_command(cx);
        cx.notify();
    }

    pub(crate) fn start_edit(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(config) = self.mcp.server(id).map(|s| s.config.clone()) else {
            return;
        };
        let mut editor = Editor::new(Typed::of(&config), window, cx);
        editor.target = Some(config.id.clone());
        editor.auto_start = config.auto_start;
        editor.auto_approve = config.auto_approve;
        self.mcp.editor = Some(editor);
        self.check_command(cx);
        cx.notify();
    }

    fn check_command(&mut self, cx: &mut Context<Self>) {
        let host = self.host.clone();
        let Some(editor) = &mut self.mcp.editor else {
            return;
        };
        let command = editor.command.read(cx).value().trim().to_string();
        // `${VAR}` is filled in by the engine, so there is nothing to look for.
        if editor.transport != Transport::Stdio || command.is_empty() || command.contains("${") {
            editor.checking = None;
            return;
        }
        editor.checking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CHECK_AFTER).await;
            let answer = commands::check_command(host, command.clone()).await;
            this.update(cx, |this, cx| {
                if let (Some(editor), Ok(check)) = (&mut this.mcp.editor, answer) {
                    editor.check = Some((command, check));
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn close_editor(&mut self, cx: &mut Context<Self>) {
        self.mcp.editor = None;
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let scope = if self.workspace.is_some() {
            self.mcp.editor.as_ref().map(|e| e.scope)
        } else {
            Some(Scope::Global)
        };
        let Some(editor) = &self.mcp.editor else {
            return;
        };
        if editor.saving {
            return;
        }
        let scope = scope.unwrap_or_default();
        let configs: Result<Vec<ServerConfig>, String> = if let Some(id) = &editor.target {
            match self.mcp.server(id) {
                Some(server) => editor.typed(cx).over(&server.config).map(|mut config| {
                    config.auto_start = editor.auto_start;
                    config.auto_approve = editor.auto_approve;
                    vec![config]
                }),
                None => Err("This server is no longer there.".into()),
            }
        } else if editor.raw_json {
            form::import(&editor.json.read(cx).value(), scope)
        } else {
            let mut config = editor.typed(cx).config(scope);
            config.auto_start = editor.auto_start;
            config.auto_approve = editor.auto_approve;
            Ok(vec![config])
        };
        let editing = editor.target.clone();
        let configs = match configs {
            Ok(configs) => configs,
            Err(error) => {
                if let Some(editor) = &mut self.mcp.editor {
                    editor.error = Some(error);
                }
                cx.notify();
                return;
            }
        };
        if let Some(editor) = &mut self.mcp.editor {
            editor.saving = true;
            editor.error = None;
        }
        let host = self.host.clone();
        cx.spawn(async move |this, cx| {
            let mut failure = None;
            let mut added = None;
            for config in configs {
                let shown = config.clone();
                let done = match &editing {
                    Some(id) => {
                        let action = Action::Update(Box::new(config));
                        commands::act(host.clone(), id.clone(), action).await
                    }
                    None => commands::add_server(host.clone(), config).await,
                };
                match done {
                    Ok(()) => {
                        added.get_or_insert(shown.name);
                    }
                    Err(error) => {
                        failure = Some(format!(
                            "Could not save {}: {}",
                            shown.name,
                            secrets::scrub(&error, &shown)
                        ));
                        break;
                    }
                }
            }
            let listed = commands::list_servers(host, false).await;
            this.update(cx, |this, cx| {
                if let Ok(servers) = listed {
                    this.mcp.servers = servers;
                }
                match failure {
                    Some(failure) => {
                        if let Some(editor) = &mut this.mcp.editor {
                            editor.saving = false;
                            editor.error = Some(failure);
                        }
                    }
                    None => {
                        this.mcp.editor = None;
                        this.mcp.adding = false;
                        if editing.is_none() {
                            this.mcp.open = this
                                .mcp
                                .servers
                                .iter()
                                .find(|s| Some(&s.config.name) == added.as_ref())
                                .map(|s| s.config.id.clone());
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn editor_block(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let workspace = self.workspace.is_some();
        let Some(editor) = &self.mcp.editor else {
            return div().into_any_element();
        };
        let editing = editor.target.is_some();
        let typed = editor.typed(cx);
        let ready = if editor.raw_json {
            !editor.json.read(cx).value().trim().is_empty()
        } else {
            typed.complete()
        };
        let (raw_json, scope, transport) = (editor.raw_json, editor.scope, editor.transport);
        let (auto_start, auto_approve, saving) =
            (editor.auto_start, editor.auto_approve, editor.saving);
        let note = editor.note.clone().filter(|_| !raw_json);
        let error = editor.error.clone();
        let check = editor
            .check
            .as_ref()
            .filter(|(command, _)| command == typed.command.trim())
            .map(|(_, check)| check.clone());

        let mut section = ui::section(if editing {
            "Edit configuration"
        } else {
            "Add MCP server"
        });
        let page = cx.entity();
        if !editing {
            let page = page.clone();
            section = section.badge(
                ui::segmented(
                    "add-mode",
                    "Add mode",
                    [("form", "Form"), ("json", "Raw JSON")],
                    if raw_json { "json" } else { "form" },
                )
                .on_change(move |value, _, cx| {
                    page.update(cx, |page, cx| {
                        if let Some(editor) = &mut page.mcp.editor {
                            editor.raw_json = value.as_ref() == "json";
                            editor.error = None;
                        }
                        cx.notify();
                    });
                }),
            );
        }
        if let Some(note) = note {
            section = section.row(ui::row("Before you add it").below(parts::note(note, cx)));
        }
        if workspace && !editing {
            let page = page.clone();
            let hint = if scope == Scope::Global {
                "For every project."
            } else {
                "In this project's .mcp.json, which Claude Code reads too."
            };
            section = section.row(
                ui::row("Save to").hint(hint).control(
                    ui::segmented(
                        "save-to",
                        "Save to",
                        [("global", "All projects"), ("project", "This project")],
                        if scope == Scope::Global { "global" } else { "project" },
                    )
                    .on_change(move |value, _, cx| {
                        page.update(cx, |page, cx| {
                            if let Some(editor) = &mut page.mcp.editor {
                                editor.scope = if value.as_ref() == "project" {
                                    Scope::Project
                                } else {
                                    Scope::Global
                                };
                            }
                            cx.notify();
                        });
                    }),
                ),
            );
        }

        let t = theme::get(cx);
        let gap = t.space.s3;
        let mut body = div().flex().flex_col().w_full().gap(gap).px(gap).py(gap);
        let Some(editor) = &self.mcp.editor else {
            return div().into_any_element();
        };
        if raw_json {
            body = body.child(parts::labelled(
                "Paste MCP server JSON",
                div().w_full().child(ui::text_area(&editor.json).full()),
                cx,
            ));
        } else {
            let turn = page.clone();
            body = body
                .child(parts::labelled("Name", ui::field(&editor.name).full(), cx))
                .child(parts::labelled(
                    "Transport",
                    div().flex().child(
                        ui::segmented(
                            "transport",
                            "Transport",
                            Transport::ALL.map(|t| (t.key(), t.label())),
                            transport.key(),
                        )
                        .on_change(move |value, _, cx| {
                            turn.update(cx, |page, cx| {
                                if let Some(editor) = &mut page.mcp.editor {
                                    editor.transport = Transport::ALL
                                        .into_iter()
                                        .find(|t| t.key() == value.as_ref())
                                        .unwrap_or_default();
                                }
                                page.check_command(cx);
                                cx.notify();
                            });
                        }),
                    ),
                    cx,
                ));
            if transport == Transport::Stdio {
                let mut command = div()
                    .flex()
                    .flex_col()
                    .gap(theme::get(cx).space.s1)
                    .child(ui::field(&editor.command).full());
                if let Some(check) = check {
                    command = command.child(if check.found {
                        parts::note(
                            format!("Runs {}", check.resolved.unwrap_or_default()),
                            cx,
                        )
                        .into_any_element()
                    } else {
                        ui::inline_error(
                            check.problem.unwrap_or_else(|| "Nothing was found.".into()),
                            cx,
                        )
                        .into_any_element()
                    });
                }
                body = body
                    .child(parts::labelled("Command", command, cx))
                    .child(parts::labelled(
                        "Arguments (separated by spaces)",
                        ui::field(&editor.args).full(),
                        cx,
                    ));
            } else {
                body = body
                    .child(parts::labelled("URL", ui::field(&editor.url).full(), cx))
                    .child(parts::note(
                        if transport == Transport::Http {
                            "Most hosted servers use this."
                        } else {
                            "Only for older servers."
                        },
                        cx,
                    ));
            }
            body = body.child(parts::labelled(
                "Environment variables (KEY=VALUE, one per line)",
                div().w_full().child(ui::text_area(&editor.env).full()),
                cx,
            ));
            if transport != Transport::Stdio {
                body = body.child(parts::labelled(
                    "Headers (KEY=VALUE, one per line)",
                    div().w_full().child(ui::text_area(&editor.headers).full()),
                    cx,
                ));
            }
            if editing {
                body = body.child(parts::note(
                    "Saved keys show as ••••••. Leave the dots to keep a value.",
                    cx,
                ));
            }
        }

        section = section.row(body);
        if !raw_json {
            let flag = |key: &'static str, on: bool, name: &'static str, start: bool| {
                let page = page.clone();
                ui::row(name).control(ui::switch(key, on, name).on_change(move |on, _, cx| {
                    page.update(cx, |page, cx| {
                        if let Some(editor) = &mut page.mcp.editor {
                            if start {
                                editor.auto_start = on;
                            } else {
                                editor.auto_approve = on;
                            }
                        }
                        cx.notify();
                    });
                }))
            };
            section = section
                .row(flag("form-auto-start", auto_start, "Auto-start on launch", true))
                .row(flag(
                    "form-auto-approve",
                    auto_approve,
                    "Auto-approve this server's tools",
                    false,
                ));
        }

        let word = if editing {
            "Save changes"
        } else if raw_json {
            "Import"
        } else {
            "Add server"
        };
        let cancel = ui::button("editor-cancel", "Cancel", ui::ButtonKind::Secondary, cx)
            .on_click(cx.listener(|this, _, _, cx| this.close_editor(cx)));
        let save = ui::button("editor-save", word, ui::ButtonKind::Primary, cx)
            .disabled(!ready)
            .loading(saving)
            .on_click(cx.listener(|this, _, _, cx| this.submit(cx)));
        let mut foot = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(gap)
            .px(gap)
            .py(gap);
        if let Some(error) = error {
            foot = foot.child(ui::inline_error(error, cx));
        }
        section
            .row(foot.child(parts::controls(cx).child(save).child(cancel)))
            .into_any_element()
    }
}
