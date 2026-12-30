//! Shells (today's `ShellSettings.tsx`): which shells the agent may run
//! commands in, and the command-line tools found on this computer. The engine
//! owns the registry and answers every change with the whole of it.

use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;
use serde_json::{json, Value};

use super::Tools;
use aurora_theme::{Role, TextRole as _};
use crate::block::{setting, Block};
use crate::commands::{self, FoundTool, ShellProfile};
use crate::store::Store;

fn kind_name(kind: &str) -> &str {
    match kind {
        "pwsh" => "PowerShell 7",
        "powershell" => "Windows PowerShell",
        "cmd" => "Command Prompt",
        other => other,
    }
}

fn usable(profile: &ShellProfile) -> bool {
    profile.enabled && profile.health.state != "failed"
}

/// The shell used where nothing names one (the engine's own rule): the first
/// usable in this order, a ready one before a limited one.
pub(super) fn fallback(profiles: &[ShellProfile]) -> Option<&ShellProfile> {
    ["bash", "zsh", "sh", "pwsh", "powershell", "cmd"]
        .iter()
        .find_map(|kind| {
            let mut of_kind = profiles.iter().filter(|p| p.kind == *kind && usable(p));
            let first = of_kind.clone().next();
            of_kind.find(|p| p.health.state == "ready").or(first)
        })
}

#[derive(Default)]
struct Reading {
    profiles: Option<Vec<ShellProfile>>,
    error: Option<String>,
}

pub(super) struct Shells {
    registry: Reading,
    reading: bool,
    /// What is being done: a profile's id, `scan` or `add`.
    busy: Option<String>,
    path: Entity<ui::InputState>,
    adding: bool,
    add_error: Option<String>,
    /// Added: empty the path field once there is a window.
    clear: bool,
    tools: Option<Result<Vec<FoundTool>, String>>,
    tools_open: bool,
    checking: bool,
}

impl Shells {
    pub fn new(window: &mut Window, cx: &mut Context<Tools>) -> Self {
        let path = cx.new(|cx| {
            ui::InputState::new(window, cx)
                .placeholder("C:\\Program Files\\Git\\bin\\bash.exe")
        });
        cx.subscribe(&path, |this, _, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::PressEnter { .. }) {
                this.shells.add(cx);
            }
        })
        .detach();
        Self {
            registry: Reading::default(),
            reading: false,
            busy: None,
            path,
            adding: false,
            add_error: None,
            clear: false,
            tools: None,
            tools_open: false,
            checking: false,
        }
    }

    pub fn sync(&mut self, window: &mut Window, cx: &mut Context<Tools>) {
        if std::mem::take(&mut self.clear) {
            self.path
                .update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    /// Run a command that answers with the registry.
    fn run(
        &mut self,
        busy: String,
        command: &'static str,
        args: Value,
        cx: &mut Context<Tools>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let adding = command == "shell_profiles_add";
        self.busy = Some(busy);
        self.registry.error = None;
        self.add_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let Ok(host) = this.update(cx, |this, cx| this.store.read(cx).host.clone()) else {
                return;
            };
            let found = commands::shell_profiles(&*host, command, args).await;
            let _ = this.update(cx, |this, cx| {
                let shells = &mut this.shells;
                shells.busy = None;
                match found {
                    Ok(registry) => {
                        shells.registry.profiles = Some(registry.profiles);
                        if adding {
                            shells.adding = false;
                            shells.clear = true;
                        }
                    }
                    // What was typed stays: a path is usually nearly right.
                    Err(e) if adding => shells.add_error = Some(e),
                    Err(e) => shells.registry.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn read(&mut self, cx: &mut Context<Tools>) {
        if self.reading || self.registry.profiles.is_some() || self.registry.error.is_some() {
            return;
        }
        self.reading = true;
        cx.spawn(async move |this, cx| {
            let Ok(host) = this.update(cx, |this, cx| this.store.read(cx).host.clone()) else {
                return;
            };
            let found = commands::shell_profiles(&*host, "shell_profiles_get", json!({})).await;
            let _ = this.update(cx, |this, cx| {
                let shells = &mut this.shells;
                shells.reading = false;
                match found {
                    Ok(registry) => shells.registry.profiles = Some(registry.profiles),
                    Err(e) => shells.registry.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn add(&mut self, cx: &mut Context<Tools>) {
        let path = self.path.read(cx).value().trim().to_string();
        if path.is_empty() {
            self.add_error = Some("Enter the full path to a shell executable.".into());
            cx.notify();
            return;
        }
        self.run(
            "add".into(),
            "shell_profiles_add",
            json!({ "path": path, "label": null }),
            cx,
        );
    }

    fn check_tools(&mut self, cx: &mut Context<Tools>) {
        if self.checking {
            return;
        }
        self.checking = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let Ok(host) = this.update(cx, |this, cx| this.store.read(cx).host.clone()) else {
                return;
            };
            let found = commands::shell_tools(&*host).await;
            let _ = this.update(cx, |this, cx| {
                this.shells.checking = false;
                this.shells.tools = Some(found);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn block(&mut self, _: &Entity<Store>, cx: &mut Context<Tools>) -> Block {
        self.read(cx);
        let t = theme::get(cx).clone();
        let profiles = self.registry.profiles.clone();
        let mut block =
            Block::new("Shells").description("The agent's commands run only in the ones switched on.");

        let page = cx.entity();
        let scanning = self.busy.as_deref() == Some("scan");
        let scan = ui::button(
            "shell-scan",
            if scanning { "Scanning…" } else { "Scan for shells" },
            ui::ButtonKind::Secondary,
            cx,
        )
        .icon(ui::menu::icon(ui::Name::Search))
        .loading(scanning)
        .disabled(self.busy.is_some())
        .on_click({
            let page = page.clone();
            move |_, _, cx| {
                page.update(cx, |this, cx| {
                    this.shells
                        .run("scan".into(), "shell_profiles_scan", json!({}), cx)
                });
            }
        });
        let add = ui::button("shell-add", "Add by path", ui::ButtonKind::Secondary, cx)
            .icon(ui::menu::icon(ui::Name::Plus))
            .on_click({
                let page = page.clone();
                move |_, window, cx| {
                    page.update(cx, |this, cx| {
                        this.shells.adding = !this.shells.adding;
                        this.shells.add_error = None;
                        if this.shells.adding {
                            this.shells
                                .path
                                .update(cx, |state, cx| state.focus(window, cx));
                        }
                        cx.notify();
                    });
                }
            });

        let posix = profiles.iter().flatten().any(|p| {
            usable(p) && matches!(p.kind.as_str(), "bash" | "sh" | "zsh")
        });
        let warning = profiles
            .as_ref()
            .filter(|p| !p.is_empty() && !posix)
            .map(|_| "No bash, sh or zsh is on. Rules that ask for Git Bash will fail.");
        let status = match &profiles {
            None => "Looking for shells…".to_string(),
            Some(p) if p.is_empty() => "None yet. Scan, or add one by its path.".to_string(),
            Some(p) => format!("{} on this PC", p.len()),
        };
        let mut head = setting("Shells found")
            .words("bash pwsh powershell cmd zsh scan add path")
            .hint(status)
            .control(div().flex().gap(t.space.s2).child(scan).child(add))
            .problem(self.registry.error.clone());
        if let Some(warning) = warning {
            head = head.below(
                div()
                    .text_role(Role::Help, cx)
                    .text_color(t.color.warning)
                    .child(warning),
            );
        }
        block = block.row(head, cx);

        if self.adding {
            let page = page.clone();
            let busy = self.busy.as_deref() == Some("add");
            let confirm = ui::button(
                "shell-add-confirm",
                if busy { "Checking…" } else { "Add shell" },
                ui::ButtonKind::Primary,
                cx,
            )
            .loading(busy)
            .on_click(move |_, _, cx| page.update(cx, |this, cx| this.shells.add(cx)));
            block = block.row(
                setting("Shell path")
                    .hint("To bash, sh, zsh, pwsh, powershell or cmd.")
                    .control(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space.s2)
                            .child(ui::field(&self.path).width(theme::MENU_WIDTH * 1.6))
                            .child(confirm),
                    )
                    .stacked()
                    .problem(self.add_error.clone()),
                cx,
            );
        }

        let list = profiles.unwrap_or_default();
        let fallback = fallback(&list).map(|p| p.id.clone());
        for profile in &list {
            block = block.row(self.profile_row(profile, fallback.as_deref(), cx), cx);
        }
        if !list.is_empty() {
            block = self.tools_rows(block, cx);
        }
        block
    }

    fn profile_row(
        &self,
        profile: &ShellProfile,
        fallback: Option<&str>,
        cx: &mut Context<Tools>,
    ) -> crate::block::Setting {
        let t = theme::get(cx).clone();
        let page = cx.entity();
        let id = profile.id.clone();
        let failed = profile.health.state == "failed";
        let busy = self.busy.is_some();
        let is_fallback = fallback == Some(id.as_str());

        let kind = kind_name(&profile.kind);
        let mut meta: Vec<&str> = Vec::new();
        if kind != profile.label {
            meta.push(kind);
        }
        meta.extend(profile.version.as_deref());
        meta.push(&profile.path);

        let badges = div()
            .flex()
            .flex_wrap()
            .gap(t.space.s2)
            .children(is_fallback.then(|| ui::badge("Fallback", ui::Tone::Neutral, cx)))
            .children(failed.then(|| ui::badge("Not working", ui::Tone::Danger, cx)))
            .children(
                (profile.health.state == "degraded")
                    .then(|| ui::badge("Limited", ui::Tone::Warning, cx)),
            )
            .children(
                (profile.preferred && !is_fallback)
                    .then(|| ui::badge("Your terminal default", ui::Tone::Neutral, cx)),
            );

        let button = |words: &'static str, command: &'static str, kind| {
            let (page, id) = (page.clone(), id.clone());
            ui::button(
                SharedString::from(format!("{command}-{id}")),
                words,
                kind,
                cx,
            )
            .disabled(busy)
            .on_click(move |_, _, cx| {
                let id = id.clone();
                page.update(cx, |this, cx| {
                    this.shells.run(id.clone(), command, json!({ "id": id }), cx)
                });
            })
        };
        let recheck = (profile.health.state != "ready")
            .then(|| button("Check again", "shell_profiles_verify", ui::ButtonKind::Secondary));
        let remove = (profile.source == "manual").then(|| {
            let (page, id, name) = (page.clone(), id.clone(), profile.label.clone());
            ui::button(
                SharedString::from(format!("shell-remove-{id}")),
                "Remove",
                ui::ButtonKind::Danger,
                cx,
            )
            .disabled(busy)
            .on_click(move |_, window, cx| {
                let (page, id) = (page.clone(), id.clone());
                ui::confirm(
                    window,
                    cx,
                    ui::Confirm {
                        title: format!("Remove {name}?").into(),
                        message: "Aurora forgets this shell. The program itself stays on this computer.".into(),
                        action: "Remove".into(),
                        destructive: true,
                    },
                    move |_, cx| {
                        let id = id.clone();
                        page.update(cx, |this, cx| {
                            this.shells.run(
                                id.clone(),
                                "shell_profiles_remove",
                                json!({ "id": id }),
                                cx,
                            )
                        });
                    },
                );
            })
        });

        let switch = {
            let (page, id) = (page.clone(), id.clone());
            ui::switch(
                SharedString::from(format!("shell-on-{id}")),
                profile.enabled && !failed,
                format!("Let the agent use {}", profile.label),
            )
            .disabled(failed || busy)
            .on_change(move |on, _, cx| {
                let id = id.clone();
                page.update(cx, |this, cx| {
                    this.shells.run(
                        id.clone(),
                        "shell_profiles_set_enabled",
                        json!({ "id": id, "enabled": on }),
                        cx,
                    )
                });
            })
        };

        // Nothing under the row unless there is something to put there.
        let marked = is_fallback || failed || profile.health.state == "degraded" || profile.preferred;
        let buttons = recheck.is_some() || remove.is_some();
        let under = marked || buttons || profile.health.detail.is_some();
        let below = div()
            .flex()
            .flex_col()
            .gap(t.space.s2)
            .children(marked.then_some(badges))
            .children(profile.health.detail.clone().map(|detail| {
                div()
                    .text_role(Role::Help, cx)
                    .text_color(if failed {
                        t.color.removed
                    } else {
                        t.color.warning
                    })
                    .child(detail)
            }))
            .children(buttons.then(|| div().flex().gap(t.space.s2).children(recheck).children(remove)));
        let row = setting(profile.label.clone())
            .words(&profile.path)
            .hint(meta.join(" · "))
            .control(switch);
        if under {
            row.below(below)
        } else {
            row
        }
    }

    fn tools_rows(&mut self, mut block: Block, cx: &mut Context<Tools>) -> Block {
        let t = theme::get(cx).clone();
        if self.tools_open && self.tools.is_none() {
            self.check_tools(cx);
        }
        let summary = match &self.tools {
            _ if self.checking => "Checking…".to_string(),
            Some(Err(_)) => "Could not check".to_string(),
            Some(Ok(tools)) if tools.is_empty() => "None of the usual ones found".to_string(),
            Some(Ok(tools)) => format!("{} found", tools.len()),
            None => "The programs the agent knows it can run.".to_string(),
        };
        let page = cx.entity();
        let open = self.tools_open;
        let toggle = ui::button(
            "shell-tools",
            if open { "Hide" } else { "Show" },
            ui::ButtonKind::Secondary,
            cx,
        )
        .on_click(move |_, _, cx| {
            page.update(cx, |this, cx| {
                this.shells.tools_open = !this.shells.tools_open;
                cx.notify();
            });
        });
        let failed = match &self.tools {
            Some(Err(e)) => Some(e.clone()),
            _ => None,
        };
        let mut row = setting("Command-line tools")
            .words("path inventory git node python")
            .hint(summary)
            .control(toggle)
            .problem(failed);
        if open {
            let page = cx.entity();
            let again = ui::button("shell-tools-again", "Check again", ui::ButtonKind::Secondary, cx)
                .loading(self.checking)
                .on_click(move |_, _, cx| {
                    page.update(cx, |this, cx| this.shells.check_tools(cx))
                });
            let list = self.tools.iter().flatten().flatten().map(|tool| {
                div()
                    .flex()
                    .gap(t.space.s3)
                    .text_role(Role::Name, cx)
                    .child(div().w(theme::MENU_WIDTH * 0.4).flex_none().child(tool.name.clone()))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(t.color.text_subtle)
                            .child(tool.path.clone()),
                    )
            });
            row = row.below(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space.s1)
                    .children(list)
                    .child(div().flex().child(again)),
            );
        }
        block = block.row(row, cx);
        block
    }
}

#[cfg(test)]
mod tests {
    use super::{fallback, ShellProfile};

    fn shell(id: &str, kind: &str, enabled: bool, state: &str) -> ShellProfile {
        let mut shell = ShellProfile {
            id: id.into(),
            kind: kind.into(),
            enabled,
            ..ShellProfile::default()
        };
        shell.health.state = state.into();
        shell
    }

    #[test]
    fn the_fallback_is_posix_first_and_ready_before_limited() {
        let pick = |list: &[ShellProfile]| fallback(list).map(|p| p.id.clone());
        let list = [
            shell("ps", "pwsh", true, "ready"),
            shell("limited", "bash", true, "degraded"),
            shell("good", "bash", true, "ready"),
        ];
        assert_eq!(pick(&list).as_deref(), Some("good"));
        let off = [
            shell("ps", "pwsh", true, "ready"),
            shell("off", "bash", false, "ready"),
            shell("broken", "sh", true, "failed"),
        ];
        assert_eq!(pick(&off).as_deref(), Some("ps"));
        assert_eq!(pick(&[]), None);
    }
}
