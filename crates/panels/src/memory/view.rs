use aurora_theme::{Role, TextRole};
use super::{date, Filter, Memory, INJECTED};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl Memory {
    fn fact(&self, index: usize, injected: bool, badge: bool, cx: &Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let fact = &self.facts[index];
        let id = fact.id.clone();
        let base = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(t.space.s1h)
            .py(t.space.s2)
            .border_b(theme::stroke::HAIRLINE)
            .border_color(c.border);
        if let Some(editing) = self.editing.as_ref().filter(|e| e.id == fact.id) {
            return base
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.editing = None;
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .child(ui::text_area(&editing.field).full())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space.s2)
                        .child(
                            ui::button("edit-save", "Save", ui::ButtonKind::Primary, cx)
                                .xsmall()
                                .on_click(cx.listener(|this, _, _, cx| this.save_edit(cx))),
                        )
                        .child(
                            ui::button("edit-cancel", "Cancel", ui::ButtonKind::Secondary, cx)
                                .xsmall()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.editing = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .text_role(Role::Quiet, cx)
                                .text_color(c.text_subtle)
                                .child("Enter to save · Esc to cancel"),
                        ),
                )
                .into_any_element();
        }
        let mut meta = vec![if fact.source_chat_id.is_some() {
            "From chat".to_string()
        } else {
            "Added by you".into()
        }];
        if fact.pinned {
            meta.push("Pinned".into());
        } else if injected && badge {
            meta.push("Always loaded".into());
        }
        if let Some(day) = date::label(&fact.created_at) {
            meta.push(day);
        }
        if fact.updated_at != fact.created_at {
            if let Some(day) = date::label(&fact.updated_at) {
                meta.push(format!("Updated {day}"));
            }
        }
        let pinned = fact.pinned;
        let forget_label = format!("Forget: {}", fact.text);
        let (edit_id, text_id, pin_id, forget_id) = (id.clone(), id.clone(), id.clone(), id);
        base.child(
            div()
                .id(("fact-text", index))
                .debug_selector(move || format!("fact-{index}"))
                .cursor_pointer()
                .tooltip(ui::tooltip("Click to edit"))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.edit(text_id.clone(), window, cx)),
                )
                .child(fact.text.clone()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(t.space.s1)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_role(Role::Quiet, cx)
                        .text_color(c.text_muted)
                        .child(meta.join(" · ")),
                )
                .child(
                    div()
                        .debug_selector(move || format!("fact-pin-{index}"))
                        .child(
                            ui::icon_button(
                                ("pin", index),
                                ui::Name::Pin,
                                if pinned {
                                    "Unpin — falls back to recency order"
                                } else {
                                    "Pin — keep in Always in context"
                                },
                                t.control.xs,
                                cx,
                            )
                            .when(pinned, |b| b.text_color(c.accent))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.pin(&pin_id, !pinned, cx)),
                            ),
                        ),
                )
                .child(
                    ui::icon_button(
                        ("edit", index),
                        ui::Name::Pencil,
                        "Edit memory",
                        t.control.xs,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit(edit_id.clone(), window, cx)
                    })),
                )
                .child(
                    div()
                        .debug_selector(move || format!("fact-forget-{index}"))
                        .child(
                            ui::icon_button(
                                ("forget", index),
                                ui::Name::Trash,
                                forget_label,
                                t.control.xs,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.ask_forget(forget_id.clone(), window, cx)
                                },
                            )),
                        ),
                ),
        )
        .into_any_element()
    }

    fn heading(title: &str, hint: Option<&str>, count: usize, cx: &App) -> Div {
        let t = theme::get(cx);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .pt(t.space.s2)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                                                        .child(title.to_string()),
                    )
                    .child(
                        div()
                            .text_role(Role::Quiet, cx)
                            .text_color(t.color.text_muted)
                            .child(count.to_string()),
                    ),
            )
            .children(hint.map(|hint| {
                div()
                    .text_role(Role::Quiet, cx)
                    .text_color(t.color.text_muted)
                    .text_role(Role::Help, cx)
                    .child(hint.to_string())
            }))
    }

    fn rows(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = theme::get(cx);
        let note = |words: String| {
            div()
                .py(t.space.s3)
                .text_color(t.color.text_muted)
                .child(words)
                .into_any_element()
        };
        if self.loading {
            return vec![note("Loading memories…".into())];
        }
        if self.facts.is_empty() && self.stats.is_none() && self.error.is_some() {
            // The reason is at the top; "nothing saved" would be untrue.
            return vec![];
        }
        if self.facts.is_empty() {
            return vec![ui::empty_state(
                "No saved memories yet",
                "Aurora saves important facts as you talk, or you can write one above anytime.",
                None,
                cx,
            )
            .into_any_element()];
        }
        let shown = self.shown(cx);
        let query = self.search.read(cx).value().trim().to_string();
        let filtered = !query.is_empty() || self.filter != Filter::All;
        let mut rows = Vec::new();
        if filtered {
            let title = match (query.is_empty(), self.filter) {
                (false, _) => "Matching memories",
                (true, Filter::Pinned) => "Pinned memories",
                _ => "Always in context",
            };
            rows.push(Self::heading(title, None, shown.len(), cx).into_any_element());
            rows.push(
                div()
                    .flex_none()
                    .debug_selector(|| "memory-reset".into())
                    .child(
                        ui::button("memory-reset", "Reset", ui::ButtonKind::Ghost, cx)
                            .xsmall()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.filter = Filter::All;
                                this.search.update(cx, |s, cx| s.set_value("", window, cx));
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
            if shown.is_empty() {
                rows.push(note(if query.is_empty() {
                    "No pinned memories yet. Pin any fact to keep it in Always in context.".into()
                } else {
                    format!("No memories match “{query}”.")
                }));
            }
            rows.extend(
                shown
                    .iter()
                    .map(|&(i, injected)| self.fact(i, injected, true, cx)),
            );
        } else {
            let core = self.facts.len().min(INJECTED);
            rows.push(
                Self::heading(
                    "Always in context",
                    Some("Loaded at the start of every chat — pin facts to keep them here"),
                    core,
                    cx,
                )
                .into_any_element(),
            );
            rows.extend((0..core).map(|i| self.fact(i, true, false, cx)));
            if self.facts.len() > core {
                rows.push(
                    Self::heading(
                        "Searchable memory",
                        Some("Recalled automatically when relevant to your conversation"),
                        self.facts.len() - core,
                        cx,
                    )
                    .into_any_element(),
                );
                rows.extend((core..self.facts.len()).map(|i| self.fact(i, false, false, cx)));
            }
        }
        rows
    }
}

impl Render for Memory {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let c = t.color;
        let metric = |label: &str, value: String| {
            div()
                .flex_1()
                .min_w(theme::DOCK_TAB_MAX_WIDTH / 2.)
                .flex()
                .flex_col()
                .p(t.space.s2)
                .rounded(t.radius.md)
                .bg(c.field)
                .child(
                    div()
                        .truncate()
                        .text_role(Role::Quiet, cx)
                        .text_color(c.text_muted)
                        .child(label.to_string()),
                )
                .child(div().text_role(Role::Strong, cx).child(value))
        };
        let stats = self.stats;
        let pinned = self.facts.iter().filter(|f| f.pinned).count();
        // A figure that was not read is not zero.
        let dash = || "—".to_string();
        let metrics = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .gap(t.space.s2)
            .child(metric(
                "Saved facts",
                stats.map_or_else(dash, |s| s.facts.to_string()),
            ))
            .child(metric(
                "Always loaded",
                stats.map_or_else(dash, |_| {
                    format!("{}/{INJECTED}", self.facts.len().min(INJECTED))
                }),
            ))
            .child(metric(
                "Pinned",
                stats.map_or_else(dash, |_| pinned.to_string()),
            ))
            .child(metric(
                "Indexed chats",
                stats.map_or_else(dash, |s| s.indexed_chats.to_string()),
            ));
        let blank = self.draft.read(cx).value().trim().is_empty();
        let composer = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(t.space.s1h)
            .child(
                div()
                    .text_role(Role::Strong, cx)
                    .child("Add something Aurora should remember"),
            )
            .child(
                div()
                    .debug_selector(|| "memory-draft".into())
                    .child(ui::text_area(&self.draft).full()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space.s2)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_role(Role::Quiet, cx)
                            .text_color(c.text_subtle)
                            .child("Enter to save · Shift+Enter for new line"),
                    )
                    .child(
                        ui::button("remember", "Remember", ui::ButtonKind::Primary, cx)
                            .disabled(blank)
                            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                    ),
            );
        let chosen = match self.filter {
            Filter::All => "all",
            Filter::Injected => "injected",
            Filter::Pinned => "pinned",
        };
        let weak = cx.weak_entity();
        let filters = ui::segmented(
            "memory-filter",
            "Show",
            [
                ("all", "All"),
                ("injected", "Always loaded"),
                ("pinned", "Pinned"),
            ],
            chosen,
        )
        .on_change(move |value, _, cx| {
            let filter = match value.as_ref() {
                "injected" => Filter::Injected,
                "pinned" => Filter::Pinned,
                _ => Filter::All,
            };
            let _ = weak.update(cx, |this, cx| {
                this.filter = filter;
                this.scroll = ScrollHandle::new();
                cx.notify();
            });
        });
        let rows = self.rows(cx);
        let rebuild = ui::button("rebuild", if self.rebuilding { "Rebuilding…" } else { "Rebuild search" },
                ui::ButtonKind::Secondary, cx)
            .xsmall()
            .disabled(self.rebuilding)
            .tooltip(ui::tooltip_lines(
                "Re-read every conversation on disk and rebuild the search index. Your saved facts are not touched.",
            ))
            .on_click(cx.listener(|this, _, _, cx| this.rebuild(cx)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .text_role(Role::Name, cx)
            .text_color(c.text)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_start()
                    .gap(t.space.s2)
                    .px(t.space.s6)
                    .py(t.space.s2)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_role(Role::Group, cx)
                                                                        .child("Memory"),
                            )
                            .child(
                                div()
                                    .text_role(Role::Quiet, cx)
                                    .text_color(c.text_muted)
                                    .text_role(Role::Help, cx)
                    .child("What Aurora remembers across your conversations"),
                            ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "memory-rebuild".into())
                            .child(rebuild),
                    ),
            )
            .child(crate::fill(
                "memory-bar",
                div()
                    .id("memory-body")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(t.space.s3)
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    // Today's `.agw-memory-scroll`: 24px on both sides.
                    .px(t.space.s6)
                    .pb(t.space.s4)
                    .children(
                        self.error
                            .clone()
                            .map(|e| div().flex_none().child(ui::inline_error(e, cx))),
                    )
                    .child(metrics)
                    .child(composer)
                    .child(
                        div()
                            .flex_none()
                            .debug_selector(|| "memory-search".into())
                            .child(ui::search(&self.search).full()),
                    )
                    .child(div().flex_none().child(filters))
                    .children(rows),
                &self.scroll,
            ))
    }
}
