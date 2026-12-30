//! A document inside a reply: part of the answer, with a way to the Canvas.

use std::sync::Arc;

use aurora_host::Host;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::*;

use crate::live::{self, Page};
use crate::model::{self, Record};
use crate::{body, OpenDocument, Shared};

enum Load {
    Reading,
    Ready(Record),
    Missing(String),
}

pub struct InlineDocument {
    host: Arc<dyn Host>,
    chat: String,
    artifact: String,
    /// The version this reply made; empty takes the newest.
    version: String,
    title: String,
    load: Load,
    source: bool,
    scroll: ScrollHandle,
}

impl InlineDocument {
    pub fn new(
        host: Arc<dyn Host>,
        chat: String,
        artifact: String,
        version: String,
        title: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            host,
            chat,
            artifact,
            version,
            title,
            load: Load::Reading,
            source: false,
            scroll: ScrollHandle::new(),
        };
        this.read(cx);
        this
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        let load = model::load(self.host.clone(), self.chat.clone());
        cx.spawn(async move |this, cx| {
            let answer = load.await;
            let _ = this.update(cx, |this, cx| {
                this.load = match answer {
                    Ok(bundle) => match bundle.artifacts.into_iter().find(|r| r.id == this.artifact) {
                        Some(record) => Load::Ready(record),
                        None => Load::Missing("This document is no longer in the chat.".into()),
                    },
                    Err(error) => Load::Missing(error),
                };
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for InlineDocument {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = cx.try_global::<Shared>().and_then(|s| s.open.clone());
        let asked = OpenDocument {
            chat: self.chat.clone(),
            artifact: self.artifact.clone(),
            title: self.title.clone(),
        };
        let open = open.map(|open| {
            ui::button("open-in-canvas", "Open in Canvas", ui::ButtonKind::Ghost, cx)
                .on_click(move |_, window, cx| open(asked.clone(), window, cx))
        });
        let inside: Vec<AnyElement> = match &self.load {
            Load::Reading => Vec::new(),
            Load::Missing(reason) => {
                vec![ui::inline_error(reason.clone(), cx).into_any_element()]
            }
            Load::Ready(record) => {
                let version = record.version(Some(self.version.as_str()));
                match version {
                    None => Vec::new(),
                    Some(version) if self.source => {
                        vec![body::source(&record.id, record.kind, &version.content, window, cx)]
                    }
                    Some(version) if record.kind.is_live() => {
                        let page = Page {
                            chat: self.chat.clone(),
                            artifact: record.id.clone(),
                            version: version.tag.clone(),
                            title: record.title.clone(),
                            kind: record.kind,
                            source: version.content.clone(),
                        };
                        let this = cx.entity().downgrade();
                        let show: Box<dyn Fn(&mut Window, &mut App)> = Box::new(move |_, cx| {
                            let _ = this.update(cx, |this, cx| {
                                this.source = true;
                                cx.notify();
                            });
                        });
                        vec![live::live_page(&page, show, window, cx)]
                    }
                    Some(version) => body::preview(
                        &record.id,
                        record.kind,
                        &version.content,
                        &self.scroll,
                        window,
                        cx,
                    ),
                }
            }
        };
        // "Interactive · v1": what it is, then which.
        let mut facts: Vec<String> = Vec::new();
        if let Load::Ready(record) = &self.load {
            facts.push(record.kind.label().into());
        }
        if !self.version.is_empty() {
            facts.push(self.version.clone());
        }
        let facts = facts.join(" · ");
        let t = theme::get(cx);
        div()
            .debug_selector(|| "inline-document".into())
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space.s2)
            .py(t.space.s2)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space.s2)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_role(Role::Strong, cx)
                            .child(self.title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_role(Role::Quiet, cx)
                            .text_color(t.color.text_subtle)
                            .child(facts),
                    )
                    .child(div().flex_1())
                    .children(open),
            )
            .children(inside)
    }
}
