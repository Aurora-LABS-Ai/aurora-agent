//! What Aurora remembers across conversations. The engine owns the facts and
//! the search index; this reads, filters and changes them.
mod date;
mod view;

use aurora_host::Host;
use aurora_ui as ui;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

/// The first facts in the engine's order ride into every chat.
/// Mirrors `INJECTED_FACT_COUNT` in the engine's `chat_memory/facts.rs`.
const INJECTED: usize = 5;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fact {
    id: String,
    text: String,
    pinned: bool,
    #[serde(default)]
    source_chat_id: Option<String>,
    created_at: String,
    updated_at: String,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stats {
    indexed_chats: usize,
    facts: usize,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Injected,
    Pinned,
}

/// The one fact being edited, with its own field.
struct Editing {
    id: String,
    field: Entity<ui::TextareaState>,
    _events: Subscription,
}

pub struct Memory {
    host: Arc<dyn Host>,
    facts: Vec<Fact>,
    stats: Option<Stats>,
    loading: bool,
    rebuilding: bool,
    error: Option<String>,
    filter: Filter,
    draft: Entity<ui::TextareaState>,
    search: Entity<ui::InputState>,
    editing: Option<Editing>,
    scroll: ScrollHandle,
    read: Option<Task<()>>,
    _events: Vec<Subscription>,
}

/// The factory the window registers: `.with(Kind::Memory, memory::page)`.
pub fn page(_: &crate::Tab, host: Arc<dyn Host>, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| Memory::new(host, window, cx)).into()
}

fn area(
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<Memory>,
) -> Entity<ui::TextareaState> {
    cx.new(|cx| {
        ui::TextareaState::new(window, cx)
            .auto_grow(1, 6)
            .submit_on_enter(true)
            .placeholder(placeholder)
    })
}

impl Memory {
    pub fn new(host: Arc<dyn Host>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let draft = area(
            // The field does not wrap its hint: broken here so it is read
            // whole in a narrow panel, over today's two rows.
            "Add a fact, preference, or project detail\nAurora should remember…",
            window,
            cx,
        );
        draft.update(cx, |field, cx| field.set_auto_grow(2, 6, cx));
        let search = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Search memories…"));
        let events = vec![
            cx.subscribe_in(&draft, window, |this, _, event, window, cx| match event {
                ui::InputEvent::PressEnter { shift: false, .. } => this.add(window, cx),
                ui::InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.subscribe_in(&search, window, |this, _, event, _, cx| {
                if matches!(event, ui::InputEvent::Change) {
                    this.scroll = ScrollHandle::new();
                    cx.notify();
                }
            }),
        ];
        let mut this = Self {
            host,
            facts: vec![],
            stats: None,
            loading: true,
            rebuilding: false,
            error: None,
            filter: Filter::All,
            draft,
            search,
            editing: None,
            scroll: ScrollHandle::new(),
            read: None,
            _events: events,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let host = self.host.clone();
        self.read = Some(cx.spawn(async move |this, cx| {
            let facts = host
                .call("chat_memory_list_facts", json!({}))
                .await
                .and_then(|v| serde_json::from_value::<Vec<Fact>>(v).map_err(|e| e.to_string()));
            let stats = host
                .call("chat_memory_stats", json!({}))
                .await
                .and_then(|v| serde_json::from_value::<Stats>(v).map_err(|e| e.to_string()));
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match (facts, stats) {
                    (Ok(facts), Ok(stats)) => {
                        this.facts = facts;
                        this.stats = Some(stats);
                    }
                    (Err(error), _) | (_, Err(error)) => this.error = Some(error),
                }
                cx.notify();
            });
        }));
    }

    /// Run one command; on success read the list again if `reload`, on failure
    /// put `before` back and say why.
    fn send(
        &mut self,
        command: &'static str,
        args: Value,
        before: Option<Vec<Fact>>,
        reload: bool,
        cx: &mut Context<Self>,
    ) {
        let host = self.host.clone();
        self.error = None;
        cx.spawn(async move |this, cx| {
            let answer = host.call(command, args).await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(_) => {
                        if reload {
                            this.load(cx);
                        }
                    }
                    Err(error) => {
                        if let Some(before) = before {
                            this.facts = before;
                        }
                        this.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.draft.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.draft.update(cx, |d, cx| d.set_value("", window, cx));
        // Read again, not appended: an existing fact is updated by the engine.
        self.send(
            "chat_memory_add_fact",
            json!({ "text": text }),
            None,
            true,
            cx,
        );
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        if self.rebuilding {
            return;
        }
        self.rebuilding = true;
        self.error = None;
        let host = self.host.clone();
        cx.spawn(async move |this, cx| {
            let answer = host.call("chat_memory_rebuild_index", json!({})).await;
            let _ = this.update(cx, |this, cx| {
                this.rebuilding = false;
                match answer {
                    Ok(_) => this.load(cx),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn pin(&mut self, id: &str, pinned: bool, cx: &mut Context<Self>) {
        let before = self.facts.clone();
        for fact in &mut self.facts {
            if fact.id == id {
                fact.pinned = pinned;
            }
        }
        // The engine's order, so the row moves now as it will on the next load.
        self.facts.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.created_at.cmp(&a.created_at))
        });
        self.send(
            "chat_memory_set_fact_pinned",
            json!({ "id": id, "pinned": pinned }),
            Some(before),
            false,
            cx,
        );
    }

    fn forget(&mut self, id: String, cx: &mut Context<Self>) {
        let before = self.facts.clone();
        self.facts.retain(|f| f.id != id);
        if let Some(stats) = &mut self.stats {
            stats.facts = stats.facts.saturating_sub(1);
        }
        self.send(
            "chat_memory_forget_fact",
            json!({ "id": id }),
            Some(before),
            true,
            cx,
        );
    }

    fn ask_forget(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fact) = self.facts.iter().find(|f| f.id == id) else {
            return;
        };
        let message = format!(
            "Aurora will stop knowing “{}”. This cannot be undone; you can add it again anytime.",
            fact.text
        );
        let weak = cx.weak_entity();
        ui::confirm(
            window,
            cx,
            ui::Confirm {
                title: "Forget this memory?".into(),
                message: message.into(),
                action: "Forget".into(),
                destructive: true,
            },
            move |_, cx| {
                let id = id.clone();
                let _ = weak.update(cx, |this, cx| this.forget(id, cx));
            },
        );
    }

    fn edit(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self
            .facts
            .iter()
            .find(|f| f.id == id)
            .map(|f| f.text.clone())
        else {
            return;
        };
        let field = area("Edit memory fact", window, cx);
        field.update(cx, |f, cx| f.set_value(text, window, cx));
        field.focus_handle(cx).focus(window, cx);
        let events = cx.subscribe_in(&field, window, |this, _, event, _, cx| {
            if matches!(event, ui::InputEvent::PressEnter { shift: false, .. }) {
                this.save_edit(cx);
            }
        });
        self.editing = Some(Editing {
            id,
            field,
            _events: events,
        });
        cx.notify();
    }

    /// An unchanged or blank text just ends the editing.
    fn save_edit(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.take() else {
            return;
        };
        let text = editing.field.read(cx).value().trim().to_string();
        let before = self.facts.clone();
        let Some(fact) = self.facts.iter_mut().find(|f| f.id == editing.id) else {
            return;
        };
        if text.is_empty() || text == fact.text {
            cx.notify();
            return;
        }
        fact.text = text.clone();
        self.send(
            "chat_memory_update_fact",
            json!({ "id": editing.id, "text": text }),
            Some(before),
            false,
            cx,
        );
    }

    fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    /// The facts the search and filter leave, with whether each is one of the
    /// always-loaded ones (decided before filtering).
    fn shown(&self, cx: &App) -> Vec<(usize, bool)> {
        let query = self.query(cx);
        self.facts
            .iter()
            .enumerate()
            .map(|(i, f)| (i, i < INJECTED, f))
            .filter(|(_, injected, fact)| match self.filter {
                Filter::All => true,
                Filter::Injected => *injected,
                Filter::Pinned => fact.pinned,
            })
            .filter(|(_, _, fact)| query.is_empty() || fact.text.to_lowercase().contains(&query))
            .map(|(i, injected, _)| (i, injected))
            .collect()
    }

    pub fn count(&self) -> usize {
        self.facts.len()
    }
    pub fn pinned_count(&self) -> usize {
        self.facts.iter().filter(|f| f.pinned).count()
    }
    pub fn shown_count(&self, cx: &App) -> usize {
        self.shown(cx).len()
    }
}
