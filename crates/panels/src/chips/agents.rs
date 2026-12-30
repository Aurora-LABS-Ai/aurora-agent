//! The chat header's sub-agent indicator: how many are working, and a card
//! listing every agent this conversation started. A row asks the window to
//! open that agent's tab.
use aurora_theme::{Role, TextRole};
use super::popup::{popup, HasPopup, Popup};
use crate::agents::model::{clock, now, Agent};
use aurora_host::Host;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::Sizable as _;
use gpui_kit::*;
use serde_json::{json, Value};
use std::sync::Arc;

/// What the window has to do.
pub enum AgentsEvent {
    /// Open this agent's tab: `Dock::open_agent`.
    Open {
        parent: String,
        agent: String,
        title: String,
    },
}

pub struct SubAgents {
    host: Arc<dyn Host>,
    chat: Option<String>,
    /// Newest first, running before ended.
    agents: Vec<Agent>,
    error: Option<String>,
    popup: Popup,
    scroll: ScrollHandle,
    _listen: Task<()>,
    read: Option<Task<()>>,
    tick: Option<Task<()>>,
}

impl EventEmitter<AgentsEvent> for SubAgents {}

impl HasPopup for SubAgents {
    fn popup(&mut self) -> &mut Popup {
        &mut self.popup
    }
}

impl SubAgents {
    pub fn new(host: Arc<dyn Host>, cx: &mut Context<Self>) -> Self {
        let events = host.events("agent_subagent");
        let listen = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this
                    .update(cx, |this, cx| this.changed(&event, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            host,
            chat: None,
            agents: vec![],
            error: None,
            popup: Popup::new(cx),
            scroll: ScrollHandle::new(),
            _listen: listen,
            read: None,
            tick: None,
        }
    }

    pub fn set_chat(&mut self, chat: Option<String>, cx: &mut Context<Self>) {
        if self.chat == chat {
            return;
        }
        self.chat = chat;
        self.agents.clear();
        self.error = None;
        self.popup.close();
        self.read = None;
        self.tick = None;
        self.reload(false, cx);
        cx.notify();
    }

    pub fn open_card(&mut self, cx: &mut Context<Self>) {
        self.popup.pin();
        cx.notify();
    }

    fn changed(&mut self, event: &Value, cx: &mut Context<Self>) {
        if self.chat.as_deref() != event["parentThreadId"].as_str() {
            return;
        }
        match event["type"].as_str() {
            // The card shows itself when an agent starts, so a person knows.
            Some("started") => self.reload(true, cx),
            Some("finished") => self.reload(false, cx),
            _ => {}
        }
    }

    fn reload(&mut self, announce: bool, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.clone() else {
            return;
        };
        let host = self.host.clone();
        self.read = Some(cx.spawn(async move |this, cx| {
            let answer = host
                .call("agent_subagent_list", json!({ "parentThreadId": chat }))
                .await
                .and_then(|v| serde_json::from_value::<Vec<Agent>>(v).map_err(|e| e.to_string()));
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(mut agents) => {
                        agents.sort_by_key(|a| (!a.running(), std::cmp::Reverse(a.started_at_ms)));
                        this.agents = agents;
                        this.error = None;
                        if announce {
                            this.popup.flash(cx);
                        }
                        this.clocks(cx);
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        }));
    }

    /// Redraw the elapsed times while anything runs.
    fn clocks(&mut self, cx: &mut Context<Self>) {
        if !self.agents.iter().any(Agent::running) {
            self.tick = None;
            return;
        }
        self.tick = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(theme::motion::SLOW).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        }));
    }

    /// `(running, total)`; `None` draws nothing.
    pub fn counts(&self) -> Option<(usize, usize)> {
        if self.agents.is_empty() {
            return None;
        }
        Some((
            self.agents.iter().filter(|a| a.running()).count(),
            self.agents.len(),
        ))
    }

    fn title(&self) -> String {
        let (running, total) = self.counts().unwrap_or_default();
        let s = if total == 1 { "" } else { "s" };
        if running > 0 {
            format!("{running} of {total} agent{s} working")
        } else {
            format!("{total} agent{s} in this conversation")
        }
    }

    fn card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let rows = self
            .agents
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let state = match a.status.as_str() {
                    "running" => "Working",
                    "failed" => "Failed",
                    "killed" => "Stopped",
                    _ => "Finished",
                };
                let (id, title) = (a.agent_id.clone(), a.label().to_owned());
                let kind = if a.agent_type.is_empty() {
                    state.to_owned()
                } else {
                    format!("{state} · {}", a.agent_type)
                };
                div()
                    .id(("agent-pop", i))
                    .debug_selector(move || format!("agent-pop-{i}"))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space.s2)
                    .px(t.space.s3)
                    .py(t.space.s1)
                    .cursor_pointer()
                    .hover(|d| d.bg(c.hover))
                    .tooltip(ui::tooltip(format!("Open {}", a.label())))
                    .child(crate::agents::status_mark(a, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(a.label().to_owned()))
                            .child(
                                div()
                                    .truncate()
                                    .text_role(Role::Quiet, cx)
                                    .text_color(c.text_muted)
                                    .child(kind),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(c.text_muted)
                            .child(clock(a.elapsed(now()))),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let Some(parent) = this.chat.clone() else {
                            return;
                        };
                        cx.emit(AgentsEvent::Open {
                            parent,
                            agent: id.clone(),
                            title: title.clone(),
                        });
                        this.popup.close();
                        cx.notify();
                    }))
            })
            .collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .py(t.space.s2)
            .gap(t.space.s1)
            .text_role(Role::Name, cx)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .gap(t.space.s2)
                    .px(t.space.s3)
                    .child(
                        div()
                            .flex_1()
                            .text_role(Role::Strong, cx)
                            .child("Agents"),
                    )
                    .child(div().text_color(c.text_muted).child(self.title())),
            )
            .child(crate::fit(
                "agent-pop-bar",
                div()
                    .id("agent-pop-rows")
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
                &self.scroll,
            ))
            .into_any_element()
    }
}

impl Render for SubAgents {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((running, total)) = self.counts() else {
            return match &self.error {
                Some(error) => ui::inline_error(format!("Could not read the agents: {error}"), cx)
                    .into_any_element(),
                None => div().into_any_element(),
            };
        };
        let t = theme::get(cx);
        let glyph = if running > 0 {
            Spinner::new()
                .xsmall()
                .color(t.color.accent)
                .into_any_element()
        } else {
            ui::icon(ui::Name::Users)
                .size(theme::icon::MD)
                .into_any_element()
        };
        let count = if running > 0 {
            format!("{running}/{total}")
        } else {
            total.to_string()
        };
        let chip = ui::button("agents-chip", "", ui::ButtonKind::Ghost, cx)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space.s1h)
                    .text_role(Role::Name, cx)
                    .child(glyph)
                    .text_role(Role::Quiet, cx)
            .child(count),
            );
        let tip = self.title();
        popup(self, "agents-popup", chip, tip, Self::card, false, true, cx)
    }
}
