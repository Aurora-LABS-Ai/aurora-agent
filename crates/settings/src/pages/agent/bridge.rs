//! "Other agents": the switch, the configuration to give the other agent, and
//! who is connected (today's `AgentBridgeCard.tsx`). Its Claude Code row is
//! `claude_code.rs`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

use super::Agent;
use aurora_theme::{Role, TextRole as _};
use crate::block::{setting, Block};
use crate::commands::{self, McpClientConfig, McpClientSession};
use crate::controls;
use crate::store::{Loc, Store};

pub(super) const BRIDGE: Loc = Loc::App("mcpBridgeEnabled");
/// How often the list of connected agents is asked for while it is on screen.
const POLL: Duration = Duration::from_secs(5); // theme-exempt: how often to ask, not motion

#[derive(Default)]
pub(super) struct Bridge {
    config: Option<Result<McpClientConfig, String>>,
    clients: Vec<McpClientSession>,
    /// Which window takes outside work, and whether it was asked yet.
    note: Option<String>,
    noted: bool,
    /// The list was drawn since the last time it was asked for.
    on_screen: bool,
    watching: bool,
}

/// "connected 4m ago".
fn connected_for(since_ms: i64, now_ms: i64) -> String {
    let seconds = ((now_ms - since_ms).max(0)) / 1000;
    match seconds {
        0..=59 => "just now".into(),
        60..=3599 => format!("{}m ago", (seconds + 30) / 60),
        _ => format!("{}h ago", (seconds + 1800) / 3600),
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Bridge {
    /// Read the snippet once and keep the list fresh while it is drawn.
    fn watch(&mut self, cx: &mut Context<Agent>) {
        self.on_screen = true;
        if self.watching {
            return;
        }
        self.watching = true;
        cx.spawn(async move |this, cx| {
            let Ok(host) = this.update(cx, |this, cx| this.store.read(cx).host.clone()) else {
                return;
            };
            let config = commands::mcp_client_config(&*host).await;
            if this
                .update(cx, |this, cx| {
                    this.bridge.config = Some(config);
                    cx.notify();
                })
                .is_err()
            {
                return;
            }
            loop {
                let found = commands::mcp_clients(&*host).await;
                let shown = this.update(cx, |this, cx| {
                    this.bridge.on_screen = false;
                    // A failed read keeps the last list: it must not look like
                    // everyone left.
                    if let Ok(found) = found {
                        this.bridge.clients = found;
                        cx.notify();
                    }
                });
                if shown.is_err() {
                    return;
                }
                cx.background_executor().timer(POLL).await;
                // Stop once a whole interval passed without it being drawn.
                match this.update(cx, |this, _| {
                    this.bridge.watching = this.bridge.on_screen;
                    this.bridge.watching
                }) {
                    Ok(true) => {}
                    _ => return,
                }
            }
        })
        .detach();
    }

    fn ask_who(&mut self, cx: &mut Context<Agent>) {
        if std::mem::replace(&mut self.noted, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let Ok(host) = this.update(cx, |this, cx| this.store.read(cx).host.clone()) else {
                return;
            };
            // Unanswered (a made-up host): the row says nothing about it.
            let note = commands::outside_note(&*host).await.ok().filter(|n| !n.is_empty());
            // Fails only once the page is gone.
            let _ = this.update(cx, |this, cx| {
                this.bridge.note = note;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn block(&mut self, store: &Entity<Store>, cx: &mut Context<Agent>) -> Block {
        self.ask_who(cx);
        let s = store.read(cx);
        let on = s.flag(&BRIDGE, false);
        let problem = s.failure(&[BRIDGE]);
        if on {
            self.watch(cx);
        }
        let mut block = Block::new("Other agents")
            .tab("general")
            .row(
                setting("Let other agents send work to Aurora")
                    .words("mcp server expose share bridge outside external claude code connect drive headless remote api integrate incoming")
                    .hint("They can start and stop chats here, and edit files.")
                    .control(controls::toggle(store, "mcp-bridge", "Let other agents send work to Aurora", BRIDGE, on, false))
                    .problem(problem),
                cx,
            );
        if let Some(note) = &self.note {
            block = block.row(
                setting("Where the work runs")
                    .words("status which window takes outside work aurora agent")
                    .hint(note.clone()),
                cx,
            );
        }
        if !on {
            return block;
        }

        let t = theme::get(cx).clone();
        let (snippet, failed) = match &self.config {
            None => ("Reading Aurora's location…".to_string(), None),
            Some(Ok(config)) => (config.snippet.clone(), None),
            Some(Err(_)) => (
                String::new(),
                Some("Aurora could not find its own program. Set the other agent to run “aurora mcp”.".to_string()),
            ),
        };
        let copy = matches!(&self.config, Some(Ok(_))).then(|| {
            let text = snippet.clone();
            ui::button("copy-mcp", "Copy", ui::ButtonKind::Secondary, cx)
                .icon(ui::menu::icon(ui::Name::Copy))
                .on_click(move |_, window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    ui::toast(window, cx, ui::Tone::Success, "Copied");
                })
        });
        let mut config = setting("Add this to the other agent")
            .words("mcp config json snippet command copy connect aurora mcp server path")
            .hint("Works only while this window is open.")
            .problem(failed);
        if !snippet.is_empty() {
            config = config.below(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(t.space.s2)
                    .w_full()
                    .child(
                        div()
                            .w_full()
                            .p(t.space.s3)
                            .rounded(t.radius.md)
                            .bg(t.color.field)
                            .text_role(Role::Code, cx)
                            .text_color(t.color.text_muted)
                            .child(snippet),
                    )
                    .children(copy),
            );
        }
        block = block.row(config, cx);

        let title = match self.clients.len() {
            0 => "Nothing connected".to_string(),
            n => format!("{n} connected"),
        };
        let mut list = setting(title).words("connected clients who");
        if !self.clients.is_empty() {
            let now = now_ms();
            list = list.below(div().flex().flex_col().gap(t.space.s1).children(
                self.clients.iter().map(|client| {
                    let name = client
                        .client_name
                        .clone()
                        .unwrap_or_else(|| "Unnamed agent".into());
                    let version = client.client_version.clone().unwrap_or_default();
                    div()
                        .flex()
                        .justify_between()
                        .gap(t.space.s3)
                        .items_center()
                        .text_role(Role::Name, cx)
                        .child(format!("{name} {version}"))
                        .child(div().text_role(Role::Quiet, cx).text_color(t.color.text_subtle).child(format!(
                            "pid {} · connected {}",
                            client.pid,
                            connected_for(client.connected_at_ms, now)
                        )))
                }),
            ));
        }
        block.row(list, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::connected_for;

    #[test]
    fn says_how_long_ago() {
        assert_eq!(connected_for(0, 20_000), "just now");
        assert_eq!(connected_for(0, 4 * 60_000), "4m ago");
        assert_eq!(connected_for(0, 2 * 3_600_000), "2h ago");
    }
}
