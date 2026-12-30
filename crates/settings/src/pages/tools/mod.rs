//! Tools & Approvals (today's `ToolsSettings.tsx`): the guardrails, how far
//! the file tools reach, the shells, and what each tool needs before it runs.

mod shells;

use std::collections::BTreeSet;

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;
use serde_json::{json, Value};

use crate::block::{setting, Block};
use crate::controls;
use crate::store::{Loc, Store};

const AUTO_APPROVE: Loc = Loc::App("autoApproveTools");
const AUTO_ACCEPT: Loc = Loc::App("autoAcceptChanges");
const SYNTAX: Loc = Loc::App("syntaxValidationEnabled");
const FILE_MAP: Loc = Loc::App("projectLayoutEnabled");
const ACCESS: Loc = Loc::App("workspaceAccess");
const ACCESS_MIRROR: Loc = Loc::App("allowOutsideWorkspace");

/// The tools that can be set one by one: group, then `(id, name)`.
const GROUPS: [(&str, &str, &[(&str, &str)]); 4] = [
    (
        "shell",
        "Shell Commands",
        &[
            ("shell_execute", "Run Command"),
            ("shell_spawn", "Start Background Process"),
        ],
    ),
    (
        "files",
        "File Modifications",
        &[
            ("file_write", "Write File"),
            ("file_edit", "Edit File"),
            ("move_path", "Move or Rename"),
            ("delete_path", "Delete"),
            ("folder_create", "Create Folder"),
        ],
    ),
    (
        "browser",
        "Browser · Interaction",
        &[
            ("browser_navigate", "Browse to URL"),
            ("browser_click", "Click Element"),
            ("browser_fill", "Fill Field"),
            ("browser_type", "Type Keystrokes"),
            ("browser_scroll", "Scroll Page"),
            ("browser_press_key", "Press Key"),
            ("browser_evaluate", "Run JavaScript"),
        ],
    ),
    (
        "phone",
        "Phone · Control",
        &[
            ("phone_device", "Manage Phone"),
            ("phone_touch", "Touch Phone"),
            ("phone_keys", "Type and Press Keys on Phone"),
        ],
    ),
];

const MODES: [(&str, &str); 3] = [("auto", "Auto"), ("always_ask", "Ask"), ("deny", "Deny")];

/// What is saved for a tool; a tool never set asks.
fn mode(store: &Store, tool: &'static str) -> &'static str {
    match store.text(&Loc::Tool(tool)).as_str() {
        "auto" => "auto",
        "deny" => "deny",
        _ => "always_ask",
    }
}

/// The saved scope; an install that only had the old switch gets "read".
fn access(store: &Store) -> &'static str {
    match store.text(&ACCESS).as_str() {
        "workspace" => "workspace",
        "read" => "read",
        "full" => "full",
        _ if store.flag(&ACCESS_MIRROR, false) => "read",
        _ => "workspace",
    }
}

fn summary(store: &Store, tools: &[(&'static str, &str)]) -> String {
    let count = |wanted| tools.iter().filter(|(t, _)| mode(store, t) == wanted).count();
    if count("auto") == tools.len() {
        "All auto".into()
    } else if count("deny") == tools.len() {
        "All denied".into()
    } else {
        format!("{} tools", tools.len())
    }
}

pub(crate) struct Tools {
    store: Entity<Store>,
    open: BTreeSet<&'static str>,
    shells: shells::Shells,
}

impl Tools {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let shells = shells::Shells::new(window, cx);
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let own = cx.entity();
        cx.observe_in(&own, window, |this, _, window, cx| {
            this.shells.sync(window, cx);
        })
        .detach();
        Self {
            store,
            open: BTreeSet::new(),
            shells,
        }
    }

    /// Open one group (the example's captures).
    pub fn open_group(&mut self, key: &'static str, cx: &mut Context<Self>) {
        self.open.insert(key);
        cx.notify();
    }

    pub fn blocks(&mut self, cx: &mut Context<Self>) -> Vec<Block> {
        let store = self.store.clone();
        let mut blocks = Vec::new();
        if store.read(cx).loaded() {
            blocks.push(self.guardrails(&store, cx));
            blocks.push(self.scope(&store, cx));
        }
        blocks.push(self.shells.block(&store, cx));
        if store.read(cx).tools_loaded() {
            blocks.push(self.approvals(&store, cx));
        }
        blocks
    }

    fn guardrails(&self, store: &Entity<Store>, cx: &mut Context<Self>) -> Block {
        let s = store.read(cx);
        let auto = s.flag(&AUTO_APPROVE, false);
        let tiles = [
            (
                "auto-approve",
                "Auto-approve all tools",
                "Every tool runs without asking you.",
                AUTO_APPROVE,
                auto,
                s.failure(&[AUTO_APPROVE]),
            ),
            (
                "auto-accept",
                "Auto-accept file changes",
                "Changes are saved without your review.",
                AUTO_ACCEPT,
                s.flag(&AUTO_ACCEPT, false),
                s.failure(&[AUTO_ACCEPT]),
            ),
            (
                "syntax",
                "Pre-save syntax validation",
                "A change with a syntax error is refused.",
                SYNTAX,
                s.flag(&SYNTAX, true),
                s.failure(&[SYNTAX]),
            ),
            (
                "file-map",
                "Project file map",
                "The agent knows your folders from the first message.",
                FILE_MAP,
                s.flag(&FILE_MAP, true),
                s.failure(&[FILE_MAP]),
            ),
        ];
        let mut block = Block::new("Defaults & Guardrails");
        for (id, name, hint, loc, on, problem) in tiles {
            block = block.row(
                setting(name)
                    .hint(hint)
                    .control(controls::toggle(store, id, name, loc, on, false))
                    .problem(problem),
                cx,
            );
        }
        block
    }

    fn scope(&self, store: &Entity<Store>, cx: &mut Context<Self>) -> Block {
        let s = store.read(cx);
        let access = access(s);
        let problem = s.failure(&[ACCESS, ACCESS_MIRROR]);
        let hint = match access {
            "read" => "It can read files outside when you give their path.",
            "full" => "Reads and writes anywhere, with no approval or guards.",
            _ => "The agent stays inside the open project.",
        };
        let mut row = setting("Scope")
            .words("workspace outside project boundary read write grep glob find absolute path full access")
            .hint(hint)
            .control(controls::choice(
                store,
                "access",
                "How far outside the project the file tools may reach",
                &[
                    ("workspace", "Project only"),
                    ("read", "Read anywhere"),
                    ("full", "Full access"),
                ],
                access,
                false,
                |v| {
                    vec![
                        (ACCESS, json!(v)),
                        (ACCESS_MIRROR, json!(v != "workspace")),
                    ]
                },
            ))
            .stacked()
            .problem(problem);
        if access != "workspace" {
            let (words, tone) = if access == "full" {
                ("Whole computer", ui::Tone::Danger)
            } else {
                ("Reads unrestricted", ui::Tone::Warning)
            };
            row = row.below(div().flex().child(ui::badge(words, tone, cx)));
        }
        Block::new("Access").row(row, cx)
    }

    fn approvals(&self, store: &Entity<Store>, cx: &mut Context<Self>) -> Block {
        let t = theme::get(cx).clone();
        let overridden = store.read(cx).flag(&AUTO_APPROVE, false);
        let mut block = Block::new("Per-tool Approval").description(if overridden {
            "Not used while Auto-approve all tools is on."
        } else {
            "Auto runs a tool, Ask asks you, Deny blocks it."
        });
        for (key, title, tools) in GROUPS {
            let s = store.read(cx);
            let open = self.open.contains(key);
            let meta = summary(s, tools);
            let page = cx.entity();
            let chevron = ui::disclosure_button(
                SharedString::from(format!("group-{key}")),
                open,
                title,
                cx,
            )
            .on_click(move |_, _, cx| {
                page.update(cx, |this, cx| {
                    if !this.open.remove(key) {
                        this.open.insert(key);
                    }
                    cx.notify();
                });
            });
            let head = div()
                .flex()
                .items_center()
                .justify_between()
                .gap(t.space.s3)
                .px(t.space.s2)
                .py(t.space.s2)
                .child(chevron)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space.s3)
                        .px(t.space.s2)
                        .child(
                            div()
                                .text_role(Role::Quiet, cx)
                                .text_color(t.color.text_subtle)
                                .child(meta),
                        )
                        .child(ui::badge("High risk", ui::Tone::Danger, cx)),
                );
            block = block.line(title, head);
            if !open {
                continue;
            }
            for &(tool, name) in tools {
                let s = store.read(cx);
                let chosen = mode(s, tool);
                let problem = s.failure(&[Loc::Tool(tool)]);
                block = block.row(
                    setting(name)
                        .words(tool)
                        .control(controls::choice(
                            store,
                            tool,
                            name,
                            &MODES,
                            chosen,
                            false,
                            move |v| vec![(Loc::Tool(tool), Value::String(v.to_string()))],
                        ))
                        .nested()
                        .problem(problem),
                    cx,
                );
            }
            let all = div()
                .flex()
                .items_center()
                .justify_end()
                .gap(t.space.s2)
                .px(t.space.s4)
                .py(t.space.s2)
                .child(
                    div()
                        .text_role(Role::Help, cx)
                        .text_color(t.color.text_subtle)
                        .child("Set all"),
                )
                .children(MODES.map(|(value, label)| {
                    let store = store.clone();
                    ui::button(
                        SharedString::from(format!("all-{key}-{value}")),
                        label,
                        ui::ButtonKind::Secondary,
                        cx,
                    )
                    .disabled(tools.iter().all(|(t, _)| mode(store.read(cx), t) == value))
                    .on_click(move |_, _, cx| {
                        store.update(cx, |store, cx| {
                            let changes = tools
                                .iter()
                                .map(|&(tool, _)| (Loc::Tool(tool), json!(value)))
                                .collect();
                            store.set_all(changes, cx);
                        });
                    })
                }));
            block = block.line(format!("Set all {title}"), all);
        }
        block
    }
}
