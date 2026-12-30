//! The Review tab: what the open chat's agent changed, as diffs to read. It
//! reads the saved chat only; nothing here stages, accepts or writes anything.

mod live;
pub mod model;

pub use live::{note_edit, settled};

use aurora_theme::{Role, TextRole};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use aurora_host::Host;
use aurora_theme as theme;
use aurora_transcript::diff::{DiffView, FileDiff, SplitDiff};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::json;

pub use model::Scope;

/// Lines one file draws, and all the open files together.
const FILE_LINES: usize = 600;
const ALL_LINES: usize = 3000;
/// Events after which the saved chat may hold new changes.
const CHANGES: [&str; 3] = [
    "agent_file_changed",
    "agent_turn_complete",
    "agent_turn_error",
];

/// Open a changed file where it was changed.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenFile {
    pub path: String,
    pub line: usize,
}

/// What a person chose, kept while the tab is hidden.
#[derive(Default)]
pub struct Recall {
    chat: String,
    scope: Scope,
    /// `None` until the first changes are seen.
    open: Option<HashSet<String>>,
    /// A file asked for before the changes were read.
    wanted: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Colour {
    /// Not drawn yet, so not worked out.
    Plain,
    Asked,
    Done,
}

#[derive(Clone)]
struct Row {
    path: String,
    /// The path to open: absolute where it can be worked out.
    target: String,
    diff: Rc<FileDiff>,
    /// The whole file before and after, for the colours.
    source: Arc<(String, String)>,
    colour: Colour,
    edits: u32,
    cut: bool,
    line: usize,
    /// The file is not on disk any more.
    gone: bool,
}

enum State {
    Reading,
    Failed(String),
    /// All changes, then the last turn's.
    Read(Vec<Row>, Vec<Row>),
}

pub struct Review {
    host: Arc<dyn Host>,
    chat: String,
    root: Option<String>,
    recall: Rc<RefCell<Recall>>,
    state: State,
    scroll: ScrollHandle,
    reading: Option<Task<()>>,
    _listeners: Vec<Task<()>>,
    /// A running turn's edits, as they arrive.
    _live: Subscription,
    /// How many of them were read last: another chat's are not this one's.
    live: usize,
    /// Side by side is the choice unless the person said unified.
    split: bool,
    /// The panel's width: too narrow for two columns draws one.
    width: Pixels,
}

/// The preference today's Review keeps, under the same words.
const LAYOUT: &str = "aurora.review.diffMode";
/// Two columns need this much to hold readable lines.
fn split_from() -> Pixels {
    theme::RAIL_MAX_WIDTH * 1.75
}

impl EventEmitter<OpenFile> for Review {}

type Read = (model::Change, String, bool);

/// Works out where each file is and whether it is still there.
fn locate(changes: Vec<model::Change>, root: Option<&str>) -> Vec<Read> {
    changes
        .into_iter()
        .map(|change| {
            let target = change.full_path.clone().map_or_else(
                || match root {
                    Some(root) if !root.is_empty() && !Path::new(&change.path).is_absolute() => {
                        PathBuf::from(root)
                            .join(&change.path)
                            .to_string_lossy()
                            .into_owned()
                    }
                    _ => change.path.clone(),
                },
                |full| full,
            );
            // Only an absolute path says anything about the disk.
            let gone = Path::new(&target).is_absolute() && !Path::new(&target).exists();
            (change, target, gone)
        })
        .collect()
}

/// Of a deep folder path only the last folder, behind "…/": the full path is
/// in the tooltip.
fn short_folders(dir: &str) -> String {
    let parts: Vec<&str> = dir.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [.., _, _, last] => format!("…/{last}/"),
        _ => dir.to_string(),
    }
}

fn rows(read: Vec<Read>) -> Vec<Row> {
    read.into_iter()
        .map(|(c, target, gone)| Row {
            path: c.path,
            target,
            diff: Rc::new(c.diff),
            source: c.source,
            colour: Colour::Plain,
            edits: c.edits,
            cut: c.cut,
            line: c.line,
            gone,
        })
        .collect()
}

impl Review {
    pub fn new(
        host: Arc<dyn Host>,
        chat: String,
        root: Option<String>,
        recall: Rc<RefCell<Recall>>,
        cx: &mut Context<Self>,
    ) -> Self {
        if recall.borrow().chat != chat {
            *recall.borrow_mut() = Recall {
                chat: chat.clone(),
                ..Recall::default()
            };
        }
        let listeners = CHANGES
            .map(|name| {
                let events = host.events(name);
                cx.spawn(async move |this, cx| {
                    while events.recv().await.is_ok() {
                        if this.update(cx, |this, cx| this.read(cx)).is_err() {
                            break;
                        }
                    }
                })
            })
            .into();
        let mut review = Self {
            host,
            chat,
            root,
            recall,
            state: State::Reading,
            scroll: ScrollHandle::new(),
            reading: None,
            _listeners: listeners,
            _live: cx.observe_global::<live::Live>(|this, cx| {
                if live::edits(&this.chat, cx).len() != this.live {
                    this.read(cx);
                }
            }),
            live: 0,
            split: true,
            width: px(0.),
        };
        review.read(cx);
        review.read_layout(cx);
        review
    }

    fn read_layout(&mut self, cx: &mut Context<Self>) {
        let host = self.host.clone();
        cx.spawn(async move |this, cx| {
            // Unread, or never chosen: side by side.
            if let Ok(prefs) = host.call("client_prefs_get", serde_json::json!({})).await {
                if prefs["values"][LAYOUT] == "unified" {
                    let _ = this.update(cx, |this, cx| {
                        this.split = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub fn set_split(&mut self, split: bool, cx: &mut Context<Self>) {
        self.split = split;
        let host = self.host.clone();
        let words = if split { "split" } else { "unified" };
        cx.spawn(async move |_, _| {
            let args = serde_json::json!({ "entries": [[LAYOUT, words]] });
            // A window that only looks refuses this; the choice still holds here.
            let _ = host.call("client_prefs_save", args).await;
        })
        .detach();
        cx.notify();
    }

    /// Reads the chat again; the diffs are worked out off the window's thread.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let (host, chat, root) = (self.host.clone(), self.chat.clone(), self.root.clone());
        let running = live::edits(&chat, cx);
        self.live = running.len();
        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer = if chat.is_empty() {
                Ok(serde_json::Value::Null)
            } else {
                host.call("thread_load", json!({ "threadId": chat })).await
            };
            let read = match answer {
                Ok(thread) => Ok(cx
                    .background_executor()
                    .spawn(async move {
                        let thread = live::with_live(thread, running);
                        let at =|scope| locate(model::collect(&thread, scope), root.as_deref());
                        // With one turn both lists are the same: its diffs are
                        // worked out once, not twice.
                        let last = (model::turns(&thread) > 1).then(|| at(Scope::Last));
                        (at(Scope::All), last)
                    })
                    .await),
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                this.state = match read {
                    Ok((all, last)) => {
                        let all = rows(all);
                        let last = last.map_or_else(|| all.clone(), rows);
                        State::Read(all, last)
                    }
                    Err(error) => State::Failed(error),
                };
                this.open_few();
                this.go_to_wanted();
                cx.notify();
            });
        }));
    }

    /// A small change set starts expanded, a large one folded.
    fn open_few(&mut self) {
        let State::Read(all, _) = &self.state else {
            return;
        };
        let mut recall = self.recall.borrow_mut();
        if recall.open.is_none() && !all.is_empty() {
            let open = if all.len() <= 3 {
                all.iter().map(|r| r.path.clone()).collect()
            } else {
                HashSet::new()
            };
            recall.open = Some(open);
        }
    }

    /// The changes of the chosen scope.
    fn shown(&self) -> &[Row] {
        match &self.state {
            State::Read(all, last) => match self.recall.borrow().scope {
                Scope::All => all,
                Scope::Last => last,
            },
            _ => &[],
        }
    }

    fn is_open(&self, path: &str) -> bool {
        self.recall
            .borrow()
            .open
            .as_ref()
            .is_some_and(|o| o.contains(path))
    }

    pub fn toggle(&mut self, path: &str, cx: &mut Context<Self>) {
        let mut recall = self.recall.borrow_mut();
        let open = recall.open.get_or_insert_default();
        if !open.remove(path) {
            open.insert(path.to_string());
        }
        cx.notify();
    }

    pub fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.recall.borrow_mut().scope = scope;
        cx.notify();
    }

    fn set_all(&mut self, open: bool, cx: &mut Context<Self>) {
        let paths = if open {
            self.shown().iter().map(|r| r.path.clone()).collect()
        } else {
            HashSet::new()
        };
        self.recall.borrow_mut().open = Some(paths);
        cx.notify();
    }

    /// Brings the list to one file: a click on its edit card in the chat. The
    /// path may be the call's own or the absolute one.
    pub fn focus(&mut self, path: &str, cx: &mut Context<Self>) {
        self.recall.borrow_mut().wanted = Some(path.to_string());
        self.go_to_wanted();
        cx.notify();
    }

    fn go_to_wanted(&mut self) {
        let State::Read(all, _) = &self.state else {
            return;
        };
        let Some(wanted) = self.recall.borrow_mut().wanted.take() else {
            return;
        };
        let plain = |p: &str| p.replace('\\', "/").to_lowercase();
        let wanted = plain(&wanted);
        let found = all.iter().position(|row| {
            let (path, target) = (plain(&row.path), plain(&row.target));
            target == wanted || path == wanted || wanted.ends_with(&format!("/{path}"))
        });
        let Some(index) = found else {
            return;
        };
        let path = all[index].path.clone();
        let mut recall = self.recall.borrow_mut();
        // Every file is listed under "All changes".
        recall.scope = Scope::All;
        recall.open.get_or_insert_default().insert(path);
        self.scroll.scroll_to_item(index);
    }

    /// The files of the chosen scope, as `(path, expanded, on disk)`.
    pub fn listed(&self) -> Vec<(String, bool, bool)> {
        self.shown()
            .iter()
            .map(|r| (r.path.clone(), self.is_open(&r.path), !r.gone))
            .collect()
    }

    /// The files whose code colours have been worked out.
    pub fn coloured(&self) -> Vec<String> {
        self.shown()
            .iter()
            .filter(|r| r.colour == Colour::Done)
            .map(|r| r.path.clone())
            .collect()
    }

    /// Colour the files just drawn, off the window's thread. The lines are on
    /// screen already; the colours arrive on them.
    fn colour(&mut self, drawn: Vec<(String, Arc<(String, String)>)>, cx: &mut Context<Self>) {
        for (path, source) in drawn {
            self.each_row(&source, |row| row.colour = Colour::Asked);
            let job = cx.background_executor().spawn({
                let source = source.clone();
                async move { FileDiff::new(path, &source.0, &source.1) }
            });
            cx.spawn(async move |this, cx| {
                let diff = job.await;
                let _ = this.update(cx, |this, cx| {
                    let diff = Rc::new(diff);
                    this.each_row(&source, |row| {
                        row.diff = diff.clone();
                        row.colour = Colour::Done;
                    });
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// The rows of one file's change, in both lists.
    fn each_row(&mut self, source: &Arc<(String, String)>, mut change: impl FnMut(&mut Row)) {
        if let State::Read(all, last) = &mut self.state {
            for row in all.iter_mut().chain(last) {
                if Arc::ptr_eq(&row.source, source) {
                    change(row);
                }
            }
        }
    }

    /// Why the chat could not be read.
    pub fn error(&self) -> Option<&str> {
        match &self.state {
            State::Failed(reason) => Some(reason),
            _ => None,
        }
    }

    fn file(
        &self,
        index: usize,
        row: &Row,
        left: &mut usize,
        drawn: &mut Vec<(String, Arc<(String, String)>)>,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = theme::get(cx);
        let (space, color, control) = (t.space, t.color, t.control.sm);
        let name_text = t.roles.get(Role::Name);
        let line = name_text.size * name_text.line;
        let open = self.is_open(&row.path);
        let cut_at = row.path.rfind(['/', '\\']).map_or(0, |at| at + 1);
        let (dir, name) = row.path.split_at(cut_at);
        let path = row.path.clone();
        let toggle = div()
            .id(("review-file", index))
            .debug_selector(move || format!("review-file-{index}"))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(space.s2)
            .py(space.s1h)
            .cursor_pointer()
            .tab_index(0)
            .focus_visible(move |s| s.bg(color.hover))
            .hover(move |s| s.bg(color.hover))
            .active(move |s| s.bg(color.press))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(&path, cx)))
            .child(
                ui::chevron(SharedString::from(format!("arrow-{}", row.path)), open)
                    .size(theme::icon::SM)
                    .text_color(color.text_subtle),
            )
            .child(ui::file_icon(row.target.clone()).size(theme::icon::MD))
            // The folders give way first and the name last. The name is laid
            // first, from the right; folders that do not fit whole beside it
            // wrap to a second line, which is out of sight. So they are never
            // half a word or a stray dot.
            .child(
                div()
                    .flex()
                    .flex_row_reverse()
                    .flex_wrap()
                    // Packed at the left, also with the row turned round.
                    .justify_start()
                    .flex_1()
                    .min_w_0()
                    .h(line)
                    .overflow_hidden()
                    .text_role(Role::Name, cx)
                    .child(
                        div()
                            .debug_selector(move || format!("review-name-{index}"))
                            .flex_none()
                            .max_w_full()
                            .truncate()
                            .child(name.to_string()),
                    )
                    .children((!dir.is_empty()).then(|| {
                        div()
                            .debug_selector(move || format!("review-folder-{index}"))
                            .flex_none()
                            .whitespace_nowrap()
                            .text_color(color.text_subtle)
                            .child(short_folders(dir))
                    })),
            )
            .tooltip(ui::tooltip(row.path.clone()));
        let mut head = div().flex().items_center().gap(space.s2).child(toggle);
        if row.diff.added > 0 {
            head = head.child(
                div()
                    .flex_none()
                    .text_color(color.added)
                    .child(format!("+{}", row.diff.added)),
            );
        }
        if row.diff.removed > 0 {
            head = head.child(
                div()
                    .flex_none()
                    .text_color(color.removed)
                    .child(format!("−{}", row.diff.removed)),
            );
        }
        if row.gone {
            head = head.child(ui::badge("No longer on disk", ui::Tone::Neutral, cx));
        } else {
            let (target, line) = (row.target.clone(), row.line);
            head = head.child(
                ui::icon_button(
                    ("review-open", index),
                    ui::Name::External,
                    "Open file",
                    control,
                    cx,
                )
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(OpenFile {
                        path: target.clone(),
                        line,
                    })
                })),
            );
        }
        let mut out = div()
            .flex()
            .flex_col()
            .flex_none()
            .px(space.s3)
            .border_b(theme::stroke::HAIRLINE)
            .border_color(color.border)
            .child(head);
        if !open {
            return out;
        }
        let note = |text: String| {
            div()
                .pb(space.s1h)
                .text_role(Role::Help, cx)
                .text_color(color.text_subtle)
                .child(text)
        };
        if row.edits > 1 {
            out = out.child(note(format!(
                "Changed {} times; this is the net change.",
                row.edits
            )));
        }
        if row.cut {
            out = out.child(note(
                "Only the first part of this file was kept in the chat's history.".into(),
            ));
        }
        if *left == 0 {
            return out.child(note(
                "Too much to draw at once: fold other files to see this one.".into(),
            ));
        }
        let limit = FILE_LINES.min(*left);
        *left -= row.diff.rows.len().min(limit);
        if row.colour == Colour::Plain {
            drawn.push((row.path.clone(), row.source.clone()));
        }
        let id = format!("review:{}", row.path);
        let drawn = if self.split && self.width >= split_from() {
            SplitDiff::new(id, row.diff.clone())
                .limit(limit)
                .into_any_element()
        } else {
            DiffView::new(id, row.diff.clone())
                .untitled()
                .limit(limit)
                .into_any_element()
        };
        out.child(div().pb(space.s2).child(drawn))
    }
}

/// The middle of the panel when there is nothing to list.
fn nothing(title: &'static str, words: &'static str, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(t.space.s2)
        .p(t.space.s6)
        .text_center()
        .child(
            div()
                .text_role(Role::Name, cx)
                .text_color(t.color.text_muted)
                .child(title),
        )
        .child(
            div()
                .max_w(theme::MENU_WIDTH)
                .text_role(Role::Help, cx)
                .text_color(t.color.text_subtle)
                .child(words),
        )
}

impl Render for Review {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let (space, color) = (t.space, t.color);
        match &self.state {
            State::Reading => return nothing("Reading the changes…", "", cx),
            State::Failed(reason) => {
                return div()
                    .p(space.s4)
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(space.s2)
                    .child(div().w_full().min_w_0().child(ui::inline_error(
                        format!("Could not read this chat's changes: {reason}"),
                        cx,
                    )))
                    .child(
                        div().flex().child(
                            ui::button("review-retry", "Try again", ui::ButtonKind::Secondary, cx)
                                .on_click(cx.listener(|this, _, _, cx| this.read(cx))),
                        ),
                    );
            }
            State::Read(all, _) if all.is_empty() => {
                return nothing(
                    "No file changes yet",
                    "When the agent edits files in this chat, the diffs show up here for review.",
                    cx,
                );
            }
            State::Read(..) => {}
        }
        let scope = self.recall.borrow().scope;
        let shown = self.shown();
        let added: usize = shown.iter().map(|r| r.diff.added).sum();
        let removed: usize = shown.iter().map(|r| r.diff.removed).sum();
        let all_open = !shown.is_empty() && shown.iter().all(|r| self.is_open(&r.path));
        let count = shown.len();
        let this = cx.entity().downgrade();
        let scopes = ui::segmented(
            "review-scope",
            "Which edits are shown",
            [("all", "All changes"), ("last", "Last turn")],
            if scope == Scope::All { "all" } else { "last" },
        )
        .on_change(move |next, _, cx| {
            let scope = if next.as_ref() == "all" {
                Scope::All
            } else {
                Scope::Last
            };
            let _ = this.update(cx, |this, cx| this.set_scope(scope, cx));
        });
        let bar = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(space.s2)
            .px(space.s3)
            .py(space.s2)
            .border_b(theme::stroke::HAIRLINE)
            .border_color(color.border)
            .child(scopes)
            .child({
                let this = cx.entity().downgrade();
                ui::segmented(
                    "review-layout",
                    "Diff layout",
                    [("split", "Side by side"), ("unified", "Unified")],
                    if self.split { "split" } else { "unified" },
                )
                .on_change(move |next, _, cx| {
                    let _ = this.update(cx, |this, cx| this.set_split(next.as_ref() == "split", cx));
                })
            })
            .child(
                div()
                    .text_role(Role::Help, cx)
                    .child(format!("{count} file{}", if count == 1 { "" } else { "s" })),
            )
            .when(added > 0, |d| {
                d.child(
                    div()
                        .text_role(Role::Help, cx)
                        .text_color(color.added)
                        .child(format!("+{added}")),
                )
            })
            .when(removed > 0, |d| {
                d.child(
                    div()
                        .text_role(Role::Help, cx)
                        .text_color(color.removed)
                        .child(format!("−{removed}")),
                )
            })
            .child(div().flex_1())
            .when(count > 0, |d| {
                d.child(
                    ui::button(
                        "review-all",
                        if all_open {
                            "Collapse all"
                        } else {
                            "Expand all"
                        },
                        ui::ButtonKind::Ghost,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.set_all(!all_open, cx))),
                )
            });
        let list = if count == 0 {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(space.s2)
                .p(space.s4)
                .text_role(Role::Help, cx)
                .text_color(color.text_subtle)
                .child("No edits in the last turn.")
                .child(
                    ui::button(
                        "review-show-all",
                        "Show all changes",
                        ui::ButtonKind::Secondary,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.set_scope(Scope::All, cx))),
                )
                .into_any_element()
        } else {
            // Borrowed again: the rows are drawn with the context in hand.
            let mut left = ALL_LINES;
            let mut drawn = Vec::new();
            let State::Read(all, last) = std::mem::replace(&mut self.state, State::Reading) else {
                unreachable!("checked above");
            };
            let files: Vec<Div> = match scope {
                Scope::All => &all,
                Scope::Last => &last,
            }
            .iter()
            .enumerate()
            .map(|(index, row)| self.file(index, row, &mut left, &mut drawn, cx))
            .collect();
            self.state = State::Read(all, last);
            self.colour(drawn, cx);
            crate::fill(
                "review-bar",
                div()
                    .id("review-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .children(files),
                &self.scroll,
            )
            .into_any_element()
        };
        // The width decides between two columns and one.
        let entity = cx.entity();
        let before = self.width;
        let measure = canvas(
            move |bounds, _, cx| {
                if bounds.size.width != before {
                    let width = bounds.size.width;
                    cx.defer(move |cx| {
                        entity.update(cx, |this, cx| {
                            this.width = width;
                            cx.notify();
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .child(measure)
            .child(bar)
            .child(list)
    }
}
