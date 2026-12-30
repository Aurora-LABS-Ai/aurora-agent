//! The Canvas tab: everything the open chat made, with search.

use std::sync::Arc;

use aurora_host::Host;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::model::{self, Record};
use crate::plan::PlanPanel;
use crate::{Document, OpenDocument, Shared};

pub struct Canvas {
    host: Arc<dyn Host>,
    chat: Option<String>,
    changes: u64,
    records: Vec<Record>,
    error: Option<String>,
    loading: bool,
    search: Entity<ui::InputState>,
    /// A document shown in place, when the window opens no tabs.
    opened: Option<Entity<Document>>,
    scroll: ScrollHandle,
    plan: Entity<PlanPanel>,
    /// The plan leads, as today, until a document is chosen or made.
    show_plan: bool,
    _subscriptions: Vec<Subscription>,
}

impl Canvas {
    pub fn new(host: Arc<dyn Host>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Search documents"));
        let typed = cx.subscribe(&search, |_, _, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::Change) {
                cx.notify();
            }
        });
        cx.default_global::<Shared>();
        let shared = cx.observe_global_in::<Shared>(window, |this, window, cx| {
            this.follow(window, cx);
        });
        let turns = host.events("agent_turn_complete");
        cx.spawn_in(window, async move |this, cx| {
            while turns.recv().await.is_ok() {
                if this.update_in(cx, |this, w, cx| this.load(w, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let plan = cx.new(|cx| PlanPanel::new(host.clone(), window, cx));
        let planned = cx.observe(&plan, |_, _, cx| cx.notify());
        let now = cx.global::<Shared>();
        let (chat, changes) = (now.chat.clone(), now.changes);
        let mut this = Self {
            host,
            chat,
            changes,
            records: Vec::new(),
            error: None,
            loading: false,
            search,
            opened: None,
            scroll: ScrollHandle::new(),
            plan,
            show_plan: true,
            _subscriptions: vec![typed, shared, planned],
        };
        this.load(window, cx);
        this
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.global::<Shared>();
        let (chat, changes) = (now.chat.clone(), now.changes);
        if chat != self.chat {
            self.chat = chat;
            self.records.clear();
            self.opened = None;
            self.error = None;
        } else if changes == self.changes {
            return;
        }
        self.changes = changes;
        self.load(window, cx);
    }

    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.clone() else {
            self.loading = false;
            cx.notify();
            return;
        };
        self.loading = self.records.is_empty();
        let load = model::load(self.host.clone(), chat.clone());
        cx.spawn_in(window, async move |this, cx| {
            let answer = load.await;
            let _ = this.update(cx, |this, cx| {
                // Another chat was opened while this one was being read.
                if this.chat.as_deref() != Some(chat.as_str()) {
                    return;
                }
                this.loading = false;
                match answer {
                    Ok(bundle) => {
                        // A new document takes the front from the plan.
                        if this.records.len() < bundle.artifacts.len() && !this.records.is_empty() {
                            this.show_plan = false;
                        }
                        this.records = bundle.artifacts;
                        this.error = None;
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn open(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(chat), Some(record)) = (
            self.chat.clone(),
            self.records.iter().find(|r| r.id == id),
        ) else {
            return;
        };
        let asked = OpenDocument {
            chat: chat.clone(),
            artifact: record.id.clone(),
            title: record.title.clone(),
        };
        match cx.global::<Shared>().open.clone() {
            Some(open) => open(asked, window, cx),
            None => {
                let host = self.host.clone();
                let id = asked.artifact;
                self.opened = Some(cx.new(|cx| Document::new(host, chat, id, window, cx)));
                cx.notify();
            }
        }
    }

    fn row(&self, record: &Record, found: String, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let id = record.id.clone();
        let selector = id.clone();
        div()
            .id(SharedString::from(format!("document-{id}")))
            .debug_selector(move || format!("document-{selector}"))
            .flex()
            .flex_none()
            .items_start()
            .gap(t.space.s3)
            .px(t.space.s3)
            .py(t.space.s2)
            .rounded(t.radius.md)
            .cursor_pointer()
            .hover(|s| s.bg(t.color.hover))
            .child(
                div()
                    .flex_none()
                    .pt(t.space.half)
                    .text_color(t.color.text_muted)
                    .child(ui::icon(record.kind.icon()).size(theme::icon::MD)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .debug_selector(|| "document-title".into())
                            .text_role(Role::Name, cx)
                            .truncate()
                            .child(record.title.clone()),
                    )
                    .child(
                        div()
                            .debug_selector(|| "document-facts".into())
                            .text_role(Role::Quiet, cx)
                            .text_color(t.color.text_subtle)
                            .child(record.facts()),
                    )
                    .when(!found.is_empty(), |d| {
                        d.child(
                            div()
                                .text_role(Role::Quiet, cx)
                                .text_color(t.color.text_muted)
                                .truncate()
                                .child(found),
                        )
                    }),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.open(&id, window, cx)))
    }

    /// The rows that answer the search, newest first as the engine lists them.
    pub(crate) fn shown(&self, cx: &App) -> Vec<(Record, String)> {
        let query = self.search.read(cx).value().to_string();
        self.records
            .iter()
            .filter_map(|r| r.matches(&query).map(|found| (r.clone(), found)))
            .collect()
    }
}

impl Render for Canvas {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(document) = self.opened.clone() {
            let back = ui::button("back", "All documents", ui::ButtonKind::Ghost, cx)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.opened = None;
                    cx.notify();
                }));
            let space = theme::get(cx).space;
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(div().flex().flex_none().p(space.s2).child(back))
                .child(div().flex_1().min_h_0().child(document))
                .into_any_element();
        }
        let planned = self.plan.read(cx).plan.is_some();
        let any = !self.records.is_empty();
        let on_plan = planned && (self.show_plan || !any);
        let switch = (planned && any).then(|| {
            let this = cx.entity().downgrade();
            let choice = ui::segmented(
                "canvas-source",
                "Show",
                [("plan", "Plan"), ("documents", "Documents")],
                if on_plan { "plan" } else { "documents" },
            )
            .on_change(move |value, _, cx| {
                let plan = value.as_ref() == "plan";
                let _ = this.update(cx, |this, cx| {
                    this.show_plan = plan;
                    cx.notify();
                });
            });
            div().flex().flex_none().p(theme::get(cx).space.s3).child(choice)
        });
        if on_plan {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .children(switch)
                .child(div().flex_1().min_h_0().child(self.plan.clone()))
                .into_any_element();
        }
        let count = match self.records.len() {
            1 => "1 document in this chat".to_string(),
            n => format!("{n} documents in this chat"),
        };
        let shown = self.shown(cx);
        let rows: Vec<AnyElement> = shown
            .iter()
            .map(|(record, found)| self.row(record, found.clone(), cx).into_any_element())
            .collect();
        let retry = self.error.is_some().then(|| {
            ui::button("retry", "Try again", ui::ButtonKind::Secondary, cx)
                .on_click(cx.listener(|this, _, window, cx| this.load(window, cx)))
        });
        let t = theme::get(cx);
        let space = t.space;
        let empty = if self.chat.is_none() {
            Some(("No chat open", "Open a chat to see what it made."))
        } else if self.loading {
            Some(("Reading the documents…", ""))
        } else if !any && self.error.is_none() {
            Some((
                "Nothing on Canvas yet",
                "A document, diagram or prototype the agent makes shows up here.",
            ))
        } else if any && rows.is_empty() {
            Some(("No document has those words", "Try fewer words."))
        } else {
            None
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .children(switch)
            .when(any, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .flex_col()
                        .gap(space.s2)
                        .p(space.s3)
                        .child(ui::search(&self.search).full())
                        .child(
                            div()
                                .text_role(Role::Quiet, cx)
                                .text_color(t.color.text_subtle)
                                .child(count),
                        ),
                )
            })
            .when_some(self.error.clone(), |d, error| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(space.s2)
                        .p(space.s3)
                        .child(ui::inline_error(error, cx))
                        .children(retry),
                )
            })
            .when_some(empty, |d, (title, hint)| {
                d.child(ui::empty_state(title, hint, None, cx))
            })
            .child(
                ui::with_scroll_bars(
                    "documents-bar",
                    div()
                        .id("documents")
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .px(space.s2)
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .children(rows),
                    &self.scroll,
                )
                .flex_1(),
            )
            .into_any_element()
    }
}
