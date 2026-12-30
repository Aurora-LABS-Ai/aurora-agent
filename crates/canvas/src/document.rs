//! One document: its versions, preview or source, copy and save.

use std::path::PathBuf;
use std::sync::Arc;

use aurora_host::Host;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::json;

use crate::live::{self, Page};
use crate::model::{self, Kind, Picture, Record};
use crate::{body, Shared};

pub struct Document {
    host: Arc<dyn Host>,
    chat: String,
    artifact: String,
    changes: u64,
    record: Option<Record>,
    error: Option<String>,
    loading: bool,
    /// The version asked for; `None` follows the newest.
    version: Option<String>,
    /// Why the picked version was not written down.
    unsaved: Option<String>,
    source: bool,
    versions: Option<Entity<ui::SelectState<ui::Choices>>>,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
    _version_events: Option<Subscription>,
}

impl Document {
    pub fn new(
        host: Arc<dyn Host>,
        chat: String,
        artifact: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.default_global::<Shared>();
        // Only something newly written is a reason to read again.
        let watch = cx.observe_global_in::<Shared>(window, |this, window, cx| {
            let changes = cx.global::<Shared>().changes;
            if changes != this.changes {
                this.changes = changes;
                this.load(window, cx);
            }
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
        let mut this = Self {
            changes: cx.global::<Shared>().changes,
            host,
            chat,
            artifact,
            record: None,
            error: None,
            loading: true,
            version: None,
            unsaved: None,
            source: false,
            versions: None,
            scroll: ScrollHandle::new(),
            _subscriptions: vec![watch],
            _version_events: None,
        };
        this.load(window, cx);
        this
    }

    pub fn record_title(&self) -> Option<String> {
        self.record.as_ref().map(|record| record.title.clone())
    }

    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let load = model::load(self.host.clone(), self.chat.clone());
        cx.spawn_in(window, async move |this, cx| {
            let answer = load.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.loading = false;
                match answer {
                    Ok(bundle) => {
                        // The version picked last, here or in today's window.
                        // Read only: writing the global here would read again, forever.
                        let here = cx.try_global::<Shared>().and_then(|shared| {
                            let key = (this.chat.clone(), this.artifact.clone());
                            shared.picks.get(&key).cloned()
                        });
                        let saved = bundle.selected_version_tag.filter(|_| {
                            bundle.selected_artifact_id.as_deref() == Some(this.artifact.as_str())
                        });
                        this.version = here.or(saved);
                        let found = bundle.artifacts.into_iter().find(|r| r.id == this.artifact);
                        this.error = None;
                        this.show(found, window, cx);
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show(&mut self, record: Option<Record>, window: &mut Window, cx: &mut Context<Self>) {
        if self.record == record {
            return;
        }
        self.record = record;
        let Some(record) = &self.record else {
            self.versions = None;
            return;
        };
        if record.versions.len() < 2 {
            self.versions = None;
            return;
        }
        let shown = record
            .version(self.version.as_deref())
            .map(|v| v.tag.clone())
            .unwrap_or_default();
        let choices = record
            .versions
            .iter()
            .rev()
            .map(|v| ui::Choice::new(v.tag.clone(), v.tag.clone()));
        let state = ui::select_state(choices, &shown, false, window, cx);
        self._version_events = Some(cx.subscribe(
            &state,
            |this, _, event: &ui::SelectEvent<ui::Choices>, cx| {
                if let ui::SelectEvent::Confirm(Some(tag)) = event {
                    this.choose(tag.to_string(), cx);
                }
            },
        ));
        self.versions = Some(state);
    }

    /// Show a version, and have it remembered as today's window does. A
    /// window that may not write keeps it until it closes.
    pub(crate) fn choose(&mut self, tag: String, cx: &mut Context<Self>) {
        self.version = Some(tag.clone());
        cx.default_global::<Shared>()
            .picks
            .insert((self.chat.clone(), self.artifact.clone()), tag.clone());
        let host = self.host.clone();
        let request = json!({ "request": {
            "threadId": self.chat, "artifactId": self.artifact, "versionTag": tag,
        } });
        cx.spawn(async move |this, cx| {
            let answer = host.call("thread_artifact_select", request).await;
            let _ = this.update(cx, |this, cx| {
                this.unsaved = answer
                    .err()
                    .map(|e| format!("This choice is kept until Aurora closes: {e}"));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn set_source(&mut self, source: bool, cx: &mut Context<Self>) {
        self.source = source;
        self.scroll = ScrollHandle::new();
        cx.notify();
    }

    pub(crate) fn content(&self) -> Option<&str> {
        let record = self.record.as_ref()?;
        Some(&record.version(self.version.as_deref())?.content)
    }

    fn copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(content) = self.content().map(str::to_string) else {
            return;
        };
        let picture = self
            .record
            .as_ref()
            .filter(|r| r.kind == Kind::Image)
            .and_then(|_| Picture::read(&content));
        let item = match picture {
            Some(picture) => ClipboardItem::new_string(picture.path),
            None => ClipboardItem::new_string(content),
        };
        cx.write_to_clipboard(item);
        ui::toast(window, cx, ui::Tone::Success, "Copied");
    }

    /// Write a copy where the person says. A picture copies its file.
    pub(crate) fn save_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(record), Some(content)) = (&self.record, self.content()) else {
            return;
        };
        let picture = (record.kind == Kind::Image)
            .then(|| Picture::read(content))
            .flatten();
        let (name, from, content) = match picture {
            Some(picture) => {
                let from = PathBuf::from(&picture.path);
                let extension = from.extension().and_then(|e| e.to_str()).unwrap_or("png");
                (record.file_name(extension), Some(from.clone()), String::new())
            }
            None => (
                record.file_name(record.kind.extension()),
                None,
                content.to_string(),
            ),
        };
        let start = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let asked = cx.prompt_for_new_path(&start, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let chosen = match asked.await {
                Ok(Ok(Some(path))) => path,
                // Cancelled, or the window went away.
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let said = format!("The save dialog did not open: {error}");
                    let _ = this.update_in(cx, |_, w, cx| ui::toast(w, cx, ui::Tone::Danger, said));
                    return;
                }
            };
            let target = chosen.clone();
            let written = cx
                .background_spawn(async move {
                    match from {
                        Some(from) => std::fs::copy(from, target).map(|_| ()),
                        None => std::fs::write(target, content),
                    }
                })
                .await;
            let _ = this.update_in(cx, |_, window, cx| match written {
                Ok(()) => {
                    let said = format!("Saved to {}", chosen.display());
                    ui::toast(window, cx, ui::Tone::Success, said);
                }
                Err(error) => {
                    let said = format!("Could not save {}: {error}", chosen.display());
                    ui::toast(window, cx, ui::Tone::Danger, said);
                }
            });
        })
        .detach();
    }

    fn header(&mut self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let record = self.record.clone()?;
        let t = theme::get(cx);
        let (space, color, md) = (t.space, t.color, t.control.md);
        let version = record.version(self.version.as_deref());
        let tag = version.map(|v| v.tag.clone()).unwrap_or_default();
        let older = record.latest().is_some_and(|v| v.tag != tag);
        let facts = if older {
            format!("{} · {tag} · not the newest", record.kind.label())
        } else {
            format!("{} · {tag}", record.kind.label())
        };
        let source = self.source;
        let this = cx.entity().downgrade();
        let switch = record.kind.has_preview().then(|| {
            ui::segmented(
                "view",
                "Show",
                [("preview", "Preview"), ("source", "Source")],
                if source { "source" } else { "preview" },
            )
            .on_change(move |value, _, cx| {
                let source = value.as_ref() == "source";
                let _ = this.update(cx, |this, cx| this.set_source(source, cx));
            })
        });
        let copy = ui::icon_button("copy", ui::Name::Copy, "Copy", md, cx)
            .on_click(cx.listener(|this, _, window, cx| this.copy(window, cx)));
        let save = ui::button("save", "Save a copy", ui::ButtonKind::Secondary, cx)
            .on_click(cx.listener(|this, _, window, cx| this.save_copy(window, cx)));
        // Over a design, one slim row: its tab says its name already.
        let design = live::draws(record.kind, cx);
        Some(
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(space.s2)
                .px(space.s4)
                .py(space.s2)
                .border_b_1()
                .border_color(color.border)
                .when(design && older, |d| {
                    let words = format!("{tag}, not the newest");
                    d.child(div().text_role(Role::Quiet, cx).text_color(color.text_subtle).child(words))
                })
                .when(!design, |d| d.child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .text_role(Role::Strong, cx)
                                .truncate()
                                .child(record.title.clone()),
                        )
                        .child(
                            div()
                                .text_role(Role::Quiet, cx)
                                .text_color(color.text_subtle)
                                .child(facts),
                        ),
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .when(design && !older, |d| d.w_full())
                        .items_center()
                        .gap(space.s2)
                        .when_some(self.versions.as_ref(), |d, versions| {
                            d.child(ui::select(versions).width(space.s6 * 4.))
                        })
                        .when_some(switch, |d, switch| d.child(switch))
                        .when(design, |d| d.child(div().flex_1()))
                        .child(copy)
                        .child(save),
                ),
        )
    }

    fn inside(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(record) = self.record.clone() else {
            return Vec::new();
        };
        let Some(version) = record.version(self.version.as_deref()) else {
            let empty = ui::empty_state("This document has no versions", "", None, cx);
            return vec![empty.into_any_element()];
        };
        let id = format!("{}:{}", record.id, version.tag);
        if self.source || !record.kind.has_preview() {
            return vec![body::source(&id, record.kind, &version.content, window, cx)];
        }
        if record.kind.is_live() {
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
                let _ = this.update(cx, |this, cx| this.set_source(true, cx));
            });
            return vec![live::live_page(&page, show, window, cx)];
        }
        body::preview(&id, record.kind, &version.content, &self.scroll, window, cx)
    }
}

impl Render for Document {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = self.header(cx);
        // A design fills the panel to its edges and scrolls inside itself.
        let live = !self.source
            && self.record.as_ref().is_some_and(|r| {
                live::draws(r.kind, cx) && r.version(self.version.as_deref()).is_some()
            });
        let inside = self.inside(window, cx);
        if live {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .min_h_0()
                .children(header)
                .child(
                    div()
                        .debug_selector(|| "design".into())
                        .flex_1()
                        .min_h_0()
                        .children(inside),
                )
                .into_any_element();
        }
        let gone = self.record.is_none() && !self.loading && self.error.is_none();
        let retry = self.error.is_some().then(|| {
            ui::button("retry", "Try again", ui::ButtonKind::Secondary, cx)
                .on_click(cx.listener(|this, _, window, cx| this.load(window, cx)))
        });
        let t = theme::get(cx);
        let space = t.space;
        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .children(header)
            .when_some(self.unsaved.clone(), |d, why| {
                d.child(div().px(space.s4).py(space.s2).child(ui::inline_error(why, cx)))
            })
            .when_some(self.error.clone(), |d, error| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(space.s2)
                        .p(space.s4)
                        .child(ui::inline_error(error, cx))
                        .children(retry),
                )
            })
            .when(gone, |d| {
                d.child(ui::empty_state(
                    "This document is gone",
                    "It was deleted with its chat.",
                    None,
                    cx,
                ))
            })
            .child(
                ui::with_scroll_bars(
                    "document-bar",
                    div()
                        .id("document")
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .gap(space.s3)
                        .p(space.s4)
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        // In a column that scrolls, a child must keep its height.
                        .children(inside.into_iter().map(|part| div().flex_none().child(part))),
                    &self.scroll,
                )
                .flex_1(),
            )
            .into_any_element()
    }
}
