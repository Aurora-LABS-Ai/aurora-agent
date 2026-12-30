//! "Claude Code" under Other agents (today's `ClaudeCodeLinkRow.tsx`): whether
//! it is on this PC, and Aurora's mod for it, `aurora-link`: install, update,
//! on, off, remove. The mod runs the console `aurora` beside this window.

use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;

use super::Agent;
use crate::block::{setting, Block};
use crate::commands::{self, ClaudeLink};

/// What a press asks for.
#[derive(Clone, Copy)]
enum Act {
    Switch(bool),
    Remove,
    Install,
}

#[derive(Default)]
pub(super) struct ClaudeCode {
    status: Option<Result<ClaudeLink, String>>,
    asked: bool,
    busy: bool,
    /// Why the last press did not take.
    failed: Option<String>,
}

/// The sentence under the name.
fn words(status: &ClaudeLink) -> String {
    if !status.claude_found {
        return "Claude Code is not installed on this PC.".into();
    }
    if !status.plugin_installed {
        return "aurora-link is not installed. It tells Claude when work ends.".into();
    }
    let version = status.plugin_version.as_deref().unwrap_or_default();
    let mut said = if status.plugin_enabled {
        format!("aurora-link {version} is on.")
    } else {
        format!("aurora-link {version} is off.")
    };
    if status.update_available {
        said.push_str(&format!(
            " Version {} is ready.",
            status.bundled_version
        ));
    }
    if status.dev_copies > 0 {
        said.push_str(" A development copy exists too.");
    }
    said
}

impl ClaudeCode {
    /// Ask once, the first time the row is drawn.
    fn read(&mut self, cx: &mut Context<Agent>) {
        if !self.asked {
            self.asked = true;
            self.run(None, cx);
        }
    }

    fn run(&mut self, act: Option<Act>, cx: &mut Context<Agent>) {
        if self.busy {
            return;
        }
        self.busy = act.is_some();
        self.failed = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let Ok(host) = this.update(cx, |this, cx| this.store.read(cx).host.clone()) else {
                return;
            };
            let done = match act {
                None => commands::claude_link(&*host, None).await,
                Some(Act::Switch(on)) => commands::claude_link(&*host, Some(on)).await,
                Some(Act::Remove) => commands::remove_claude_link(&*host).await,
                Some(Act::Install) => commands::install_claude_link(&*host).await,
            };
            // Fails only once the page is gone.
            let _ = this.update(cx, |this: &mut Agent, cx| {
                let row = &mut this.claude;
                row.busy = false;
                match (act, done) {
                    (None, done) => row.status = Some(done),
                    (Some(_), Ok(status)) => row.status = Some(Ok(status)),
                    // What was shown stays: nothing is known to have changed.
                    (Some(_), Err(why)) => {
                        row.failed = Some(format!("Could not change this: {why}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn add(&mut self, block: Block, cx: &mut Context<Agent>) -> Block {
        self.read(cx);
        let status = match &self.status {
            None => {
                return block.row(
                    setting("Claude Code")
                        .words("aurora-link mod plugin")
                        .hint("Looking for Claude Code on this PC…"),
                    cx,
                )
            }
            Some(Err(why)) => {
                return block.row(
                    setting("Claude Code")
                        .words("aurora-link mod plugin")
                        .problem(Some(format!("Could not ask about Claude Code: {why}"))),
                    cx,
                )
            }
            Some(Ok(status)) => status.clone(),
        };
        let title = match &status.claude_version {
            Some(version) => format!("Claude Code {version}"),
            None => "Claude Code".to_string(),
        };
        let mut row = setting(title)
            .words("aurora-link mod plugin install update")
            .hint(words(&status))
            .problem(self.failed.clone().or_else(|| status.error.clone()));
        let install = (status.claude_found && (!status.plugin_installed || status.update_available))
            .then(|| {
                let page = cx.entity();
                let update = status.plugin_installed;
                let label = match (self.busy, update) {
                    (true, _) => "Working…",
                    (false, true) => "Update",
                    (false, false) => "Install",
                };
                ui::button("claude-link-install", label, ui::ButtonKind::Secondary, cx)
                    .disabled(self.busy)
                    .on_click(move |_, window, cx| {
                        let page = page.clone();
                        ui::confirm(
                            window,
                            cx,
                            ui::Confirm {
                                title: if update { "Update aurora-link?" } else { "Install aurora-link into Claude Code?" }.into(),
                                message: "Aurora writes the mod's files into its own data folder and asks Claude Code to install it for your user account. The mod runs the aurora.exe beside this window. Remove takes it out of Claude Code again.".into(),
                                action: if update { "Update" } else { "Install" }.into(),
                                destructive: false,
                            },
                            move |_, cx| {
                                page.update(cx, |this, cx| this.claude.run(Some(Act::Install), cx));
                            },
                        );
                    })
            });
        if !status.plugin_installed {
            if let Some(install) = install {
                row = row.control(install);
            }
        } else if status.claude_found {
            let page = cx.entity();
            let (flip, on) = (page.clone(), status.plugin_enabled);
            let switch = ui::button(
                "claude-link-switch",
                if on { "Turn off" } else { "Turn on" },
                ui::ButtonKind::Secondary,
                cx,
            )
            .disabled(self.busy)
            .on_click(move |_, _, cx| {
                flip.update(cx, |this, cx| this.claude.run(Some(Act::Switch(!on)), cx));
            });
            let remove = ui::button("claude-link-remove", "Remove", ui::ButtonKind::Danger, cx)
                .disabled(self.busy)
                .on_click(move |_, window, cx| {
                    let page = page.clone();
                    ui::confirm(
                        window,
                        cx,
                        ui::Confirm {
                            title: "Remove aurora-link from Claude Code?".into(),
                            message: "Claude Code sessions started from now on will not hear when Aurora's work ends. Install puts it back.".into(),
                            action: "Remove".into(),
                            destructive: true,
                        },
                        move |_, cx| {
                            page.update(cx, |this, cx| this.claude.run(Some(Act::Remove), cx));
                        },
                    );
                });
            let gap = aurora_theme::get(cx).space.s2;
            row = row.control(div().flex().gap(gap).children(install).child(switch).child(remove));
        }
        block.row(row, cx)
    }
}
