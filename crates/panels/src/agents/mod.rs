//! The conversation's sub-agents: the list, one agent's own tab, and the run
//! replayed as a graph, a timeline and messages. The engine owns the agents;
//! this reads their list, their conversations and their live stream.
mod card;
mod graph;
mod list;
mod messages;
pub mod model;
mod own;
mod replay;
mod saved;
mod swarm;
mod tail;
mod timeline;

use crate::Dock;
use aurora_chat_model::{ChatEvent, Item};
use aurora_host::Host;
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use aurora_ui as ui;
use gpui_kit::*;
pub(crate) use card::tile;
pub use card::CardEvent;
pub(crate) use list::status_mark;
use model::{clip, flat, now, string, Agent};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};
use swarm::Exchanges;

const VIEWS: [&str; 4] = ["Agents", "Graph", "Timeline", "Messages"];

/// What outlives the panel while the dock is mounted elsewhere.
#[derive(Default)]
pub(crate) struct Recall {
    view: usize,
    /// Open rows, as `parent/agent`.
    open: HashSet<String>,
    /// The newest message seen in Messages, per conversation.
    seen: HashMap<String, i64>,
}

#[derive(Default)]
struct Child {
    /// What it is doing now, from its live stream.
    line: String,
    turn: String,
    talk: Exchanges,
    tail: tail::Tail,
    loaded: bool,
    error: Option<String>,
    /// The full conversation, in the agent's own tab only.
    view: Option<Entity<TranscriptView>>,
    loading: Option<Task<()>>,
    stopping: Option<Task<()>>,
    /// Bumped when the stream moves between words, thoughts and tools, so each
    /// run of text is one item.
    serial: usize,
    last_kind: String,
}

impl Child {
    fn apply(&mut self, agent: &Agent, event: &Value, cx: &mut App) {
        let kind = string(event, "type");
        if self.last_kind != kind {
            self.serial += 1;
        }
        if let Some(line) = tail::now_line(event) {
            self.line = if kind == "text_delta" && self.last_kind == kind {
                clip(&format!("{}{}", self.line, string(event, "delta")), 180)
            } else {
                line
            };
        }
        self.tail.apply(event, &self.turn, self.serial);
        self.tail.follow(theme::get(cx).space.s5);
        match kind {
            "tool_use" | "tool_execution_start" | "tool_execution_result" => {
                self.talk.call(
                    string(event, "id"),
                    now(),
                    string(event, "name"),
                    &event["input"],
                );
            }
            "queued_message_injected" => {
                self.talk.from_main(
                    agent,
                    string(event, "id").into(),
                    now(),
                    string(event, "text"),
                );
            }
            _ => {}
        }
        if let Some(view) = &self.view {
            let chat_id = agent.agent_id.clone();
            let item_id = format!("{}:{}", self.turn, self.serial);
            let call_id = string(event, "id");
            let item = match kind {
                "text_delta" | "thinking" => {
                    let text =
                        string(event, if kind == "thinking" { "text" } else { "delta" }).to_owned();
                    if self.last_kind == kind {
                        Some(ChatEvent::TextDelta {
                            chat_id,
                            item_id,
                            text,
                        })
                    } else {
                        let item = if kind == "thinking" {
                            Item::Thinking {
                                id: item_id,
                                text,
                                started_at: Some(now()),
                                duration_ms: None,
                            }
                        } else {
                            Item::Assistant {
                                id: item_id,
                                markdown: text,
                            }
                        };
                        Some(ChatEvent::ItemUpsert { chat_id, item })
                    }
                }
                "tool_use" | "tool_execution_start" | "tool_execution_result" => {
                    Some(ChatEvent::ItemUpsert {
                        chat_id,
                        item: saved::tool_item(
                            call_id.into(),
                            string(event, "name").into(),
                            event["input"].to_string(),
                            event["content"].as_str().map(String::from),
                            event["is_error"] == true,
                        ),
                    })
                }
                "queued_message_injected" => Some(ChatEvent::ItemUpsert {
                    chat_id,
                    item: Item::User {
                        id: item_id,
                        text: string(event, "text").into(),
                        started_at: Some(now()),
                        ended_at: None,
                        pictures: vec![],
                    },
                }),
                _ => None,
            };
            if let Some(event) = item {
                view.update(cx, |v, cx| v.apply(&event, cx));
            }
        }
        self.last_kind = kind.into();
    }
}

pub struct Agents {
    host: Arc<dyn Host>,
    parent: String,
    /// Set in one agent's own tab, and in its card beside the rail.
    only: Option<String>,
    /// Set when this draws a card beside the icon rail.
    card: Option<card::State>,
    dock: WeakEntity<Dock>,
    recall: Rc<RefCell<Recall>>,
    /// Oldest first, as the engine lists them.
    rows: Vec<Agent>,
    children: HashMap<String, Child>,
    listed: bool,
    error: Option<String>,
    view: usize,
    scroll: ScrollHandle,
    /// The row under the pointer: its buttons take room only then.
    hovered: Option<String>,
    list: Option<Task<()>>,
    listeners: Vec<Task<()>>,
    replay: replay::Replay,
    /// Live lines that arrived before the list did, by turn.
    early: HashMap<String, String>,
    focus: FocusHandle,
}

impl Agents {
    pub(crate) fn new(
        host: Arc<dyn Host>,
        parent: String,
        only: Option<String>,
        dock: WeakEntity<Dock>,
        recall: Rc<RefCell<Recall>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let view = if only.is_some() {
            0
        } else {
            recall.borrow().view
        };
        let seen = recall.borrow().seen.get(&parent).copied();
        let mut panel = Self {
            host,
            parent,
            only,
            card: None,
            dock,
            recall,
            rows: vec![],
            children: HashMap::new(),
            listed: false,
            error: None,
            view,
            scroll: ScrollHandle::new(),
            hovered: None,
            list: None,
            listeners: vec![],
            replay: replay::Replay {
                seen,
                ..Default::default()
            },
            early: HashMap::new(),
            focus: cx.focus_handle(),
        };
        cx.on_release(|this: &mut Self, _| this.remember_seen())
            .detach();
        if panel.parent.is_empty() {
            return panel;
        }
        let events = panel.host.events("agent_subagent");
        let live = panel.host.events("agent_event");
        panel
            .listeners
            .push(cx.spawn_in(window, async move |this, cx| {
                while let Ok(v) = events.recv().await {
                    if this
                        .update_in(cx, |s, w, cx| s.lifecycle(v, w, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        panel.listeners.push(cx.spawn(async move |this, cx| {
            while let Ok(v) = live.recv().await {
                if this.update(cx, |s, cx| s.streamed(&v, cx)).is_err() {
                    break;
                }
            }
        }));
        // The clocks of running agents.
        panel.listeners.push(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(theme::motion::SLOW).await;
            let alive = this.update(cx, |s, cx| {
                if s.rows.iter().any(Agent::running) {
                    cx.notify();
                }
            });
            if alive.is_err() {
                break;
            }
        }));
        panel.refresh(window, cx);
        panel
    }

    fn streamed(&mut self, v: &Value, cx: &mut Context<Self>) {
        let turn = v["turnId"]
            .as_str()
            .or_else(|| v["turn_id"].as_str())
            .unwrap_or_default();
        if turn.is_empty() {
            return;
        }
        let found = self.rows.iter().find(|a| {
            self.children
                .get(&a.agent_id)
                .is_some_and(|c| c.turn == turn)
        });
        if let Some(agent) = found {
            if let Some(child) = self.children.get_mut(&agent.agent_id) {
                child.apply(agent, &v["event"], cx);
                cx.notify();
            }
        } else if !self.listed && self.early.len() < 64 {
            if let Some(line) = tail::now_line(&v["event"]) {
                self.early.insert(turn.into(), line);
            }
        }
    }

    fn lifecycle(&mut self, v: Value, window: &mut Window, cx: &mut Context<Self>) {
        if v["parentThreadId"] != self.parent {
            return;
        }
        let id = string(&v, "agentId").to_owned();
        if id.is_empty() || self.only.as_ref().is_some_and(|x| *x != id) {
            return;
        }
        let child = self.children.entry(id.clone()).or_default();
        match string(&v, "type") {
            "started" => {
                child.turn = string(&v, "turnId").into();
                child.line.clear();
                child.loaded = false;
                child.last_kind.clear();
            }
            "finished" => {
                child.turn.clear();
                child.loaded = false;
                child.line.clear();
            }
            "message" => {
                let text = string(&v, "text");
                if v["delivered"] == true {
                    if let Some(agent) = self.rows.iter().find(|a| a.agent_id == id) {
                        child
                            .talk
                            .from_main(agent, format!("message-{}", now()), now(), text);
                    }
                    child.tail.parent(text, false);
                } else {
                    child.tail.parent(&flat(text), true);
                }
                cx.notify();
                return;
            }
            "report" => child.loaded = false,
            _ => return,
        }
        self.refresh(window, cx);
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let host = self.host.clone();
        let parent = self.parent.clone();
        self.list = Some(cx.spawn_in(window, async move |this, cx| {
            let result = host
                .call("agent_subagent_list", json!({ "parentThreadId": parent }))
                .await
                .and_then(|v| serde_json::from_value::<Vec<Agent>>(v).map_err(|e| e.to_string()));
            let _ = this.update_in(cx, |s, w, cx| {
                match result {
                    Err(e) => s.error = Some(e),
                    Ok(mut rows) => {
                        s.error = None;
                        s.listed = true;
                        if let Some(id) = &s.only {
                            rows.retain(|a| a.agent_id == *id);
                        }
                        let ids = rows
                            .iter()
                            .map(|a| a.agent_id.clone())
                            .collect::<HashSet<_>>();
                        s.children.retain(|id, _| ids.contains(id));
                        for a in &mut rows {
                            let child = s.children.entry(a.agent_id.clone()).or_default();
                            if let Some(turn) = &a.turn_id {
                                child.turn = turn.clone();
                            }
                            if let Some(line) = s.early.remove(&child.turn) {
                                child.line = line;
                            }
                            if let Some(result) = &mut a.result {
                                *result = clip(result, 1600);
                            }
                        }
                        s.early.clear();
                        s.rows = rows;
                        s.load_visible(w, cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn open_key(&self, id: &str) -> String {
        format!("{}/{id}", self.parent)
    }

    fn is_open(&self, id: &str) -> bool {
        self.recall.borrow().open.contains(&self.open_key(id))
    }

    /// Read the conversations the current view draws from.
    fn load_visible(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self
            .rows
            .iter()
            .filter(|a| self.only.is_some() || self.view != 0 || self.is_open(&a.agent_id))
            .map(|a| a.agent_id.clone())
            .collect::<Vec<_>>();
        for id in ids {
            self.load(id, window, cx);
        }
    }

    fn load(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        // A card draws the short tail only, never the whole conversation.
        let own = self.only.is_some() && self.card.is_none();
        let child = self.children.entry(id.clone()).or_default();
        if child.loaded && (!own || child.view.is_some()) {
            return;
        }
        let host = self.host.clone();
        let parent = self.parent.clone();
        child.loading = Some(cx.spawn_in(window, async move |this, cx| {
            let result = host
                .call(
                    "subagent_thread_load",
                    json!({ "parentThreadId": parent, "agentId": id }),
                )
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                let Some(a) = s.rows.iter().find(|a| a.agent_id == id) else {
                    return;
                };
                let Some(c) = s.children.get_mut(&id) else {
                    return;
                };
                match result.and_then(|v| saved::decode(v, a)) {
                    Err(e) => c.error = Some(e),
                    Ok((lines, transcript)) => {
                        c.error = None;
                        c.loaded = true;
                        c.talk.read(a, &lines);
                        c.tail.load(&lines);
                        c.tail.scroll.scroll_to_bottom();
                        if own && !transcript.items.is_empty() {
                            let view = c.view.get_or_insert_with(|| {
                                cx.new(|cx| {
                                    let mut view = TranscriptView::new(w, cx);
                                    // Over what the main agent said to it.
                                    view.label_user("Parent agent", cx);
                                    view
                                })
                            });
                            view.update(cx, |v, cx| {
                                v.show(transcript, cx);
                                if a.running() && !c.turn.is_empty() {
                                    v.apply(
                                        &ChatEvent::TurnStarted {
                                            chat_id: id.clone(),
                                            turn_id: c.turn.clone(),
                                            started_at: a.started_at_ms,
                                        },
                                        cx,
                                    );
                                }
                            });
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    fn stop(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(agent) = self.rows.iter().find(|a| a.agent_id == id && a.running()) else {
            return;
        };
        let weak = cx.weak_entity();
        ui::confirm(
            window,
            cx,
            ui::Confirm {
                title: format!("Stop {}?", agent.label()).into(),
                message: "The agent will stop working on this task.".into(),
                action: "Stop".into(),
                destructive: true,
            },
            move |w, cx| {
                let id = id.clone();
                let _ = weak.update(cx, |s, cx| {
                    let host = s.host.clone();
                    let Some(c) = s.children.get_mut(&id) else {
                        return;
                    };
                    c.stopping = Some(cx.spawn_in(w, async move |this, cx| {
                        let result = host
                            .call("agent_subagent_kill", json!({ "agentId": id }))
                            .await;
                        let _ = this.update_in(cx, |s, w, cx| {
                            match result {
                                Ok(Value::Bool(true)) => s.refresh(w, cx),
                                Ok(_) => s.error = Some("The agent was not running.".into()),
                                Err(e) => s.error = Some(e),
                            }
                            if let Some(c) = s.children.get_mut(&id) {
                                c.stopping = None;
                            }
                            cx.notify();
                        });
                    }));
                    cx.notify();
                });
            },
        );
    }

    fn remember_seen(&mut self) {
        if self.view != 3 {
            return;
        }
        let newest = self.all_messages().last().map(|(_, m)| m.at);
        if let Some(at) = newest {
            self.recall
                .borrow_mut()
                .seen
                .insert(self.parent.clone(), at);
        }
    }

    pub fn count(&self) -> usize {
        self.rows.len()
    }

    pub fn live_line(&self, id: &str) -> Option<&str> {
        self.children.get(id).map(|c| c.line.as_str())
    }

    /// Rows open in the list.
    pub fn previews(&self) -> usize {
        self.rows
            .iter()
            .filter(|a| self.is_open(&a.agent_id))
            .count()
    }

    pub fn current_view(&self) -> usize {
        self.view
    }

    pub fn offset(&self) -> Pixels {
        self.scroll.offset().y
    }

    /// How many messages passed between the main agent and its agents.
    pub fn message_count(&self) -> usize {
        self.all_messages().len()
    }

    pub fn change_view(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= VIEWS.len() || self.view == index {
            return;
        }
        self.remember_seen();
        self.replay.seen = self.recall.borrow().seen.get(&self.parent).copied();
        self.view = index;
        self.recall.borrow_mut().view = index;
        self.scroll = ScrollHandle::new();
        if index == 0 {
            self.replay.play = None;
        }
        self.load_visible(window, cx);
        cx.notify();
    }
}
