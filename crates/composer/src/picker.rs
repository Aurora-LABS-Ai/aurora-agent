//! The `@` picker's state: the project's file list, the search, the keys.

use std::sync::Arc;

use aurora_host::Host;
use aurora_ui as ui;
use gpui_kit::component::input::InlineToken;
use gpui_kit::{AppContext as _, Context, ScrollHandle, Task, Window};
use serde_json::{json, Value};

use crate::mention::{self, Group, Index};
use crate::{menu, Composer};

#[derive(Default)]
pub struct Picker {
    host: Option<Arc<dyn Host>>,
    root: Option<String>,
    index: Arc<Index>,
    /// The side panel's file tabs, in their order.
    open_files: Vec<String>,
    /// Paths this chat read or changed, newest first.
    in_chat: Vec<String>,
    /// Byte offset of the `@` and what follows it, while the list is open.
    at: Option<(usize, String)>,
    /// Escape closed this one; it stays closed until the text changes.
    dismissed: Option<(usize, String)>,
    pub groups: Vec<Group>,
    pub selected: usize,
    pub scroll: ScrollHandle,
    /// Why the file list could not be read.
    pub error: Option<String>,
    // Dropping a task cancels it, so an older search can never land after a
    // newer one.
    search: Option<Task<()>>,
    load: Option<Task<()>>,
    /// Asks the window for its open terminals.
    terminals: Option<Terminals>,
}

type Terminals = std::rc::Rc<dyn Fn(&gpui_kit::App) -> Vec<mention::OpenTerminal>>;

impl Picker {
    pub fn query(&self) -> Option<&str> {
        self.at.as_ref().map(|(_, query)| query.as_str())
    }

    pub fn root(&self) -> Option<&str> {
        self.root.as_deref()
    }

    pub fn has_project(&self) -> bool {
        self.root.is_some()
    }

    pub fn rows(&self) -> usize {
        self.groups.iter().map(|group| group.rows.len()).sum()
    }

    pub fn sizes(&self) -> impl Iterator<Item = usize> + '_ {
        self.groups.iter().map(|group| group.rows.len())
    }

    pub fn close(&mut self) {
        self.dismissed = self.at.take();
        self.groups.clear();
    }

    pub fn sections(&self) -> Vec<menu::Section> {
        self.groups
            .iter()
            .map(|group| menu::Section {
                label: group.label,
                rows: group
                    .rows
                    .iter()
                    .map(|row| menu::Item {
                        icon: match (&row.entry.terminal, row.entry.folder) {
                            (Some(_), _) => ui::Name::Terminal,
                            (None, true) => ui::Name::Folder,
                            (None, false) => ui::Name::FileRead,
                        },
                        path: row.entry.terminal.is_none().then(|| (row.entry.rel.clone(), row.entry.folder)),
                        name: row.entry.name().to_string(),
                        matches: row.matches.clone(),
                        source: None,
                        detail: row.entry.parent().to_string(),
                        code: true,
                    })
                    .collect(),
            })
            .collect()
    }

    /// Whether the list is on screen: open, and with something to say.
    pub fn open(&self) -> bool {
        self.at.as_ref().is_some_and(|(_, query)| {
            !self.groups.is_empty() || (!query.is_empty() && !self.index.is_empty())
        })
    }
}

impl Composer {
    /// The project whose files `@` lists. `None` (Aurora Chat) turns `@` off.
    pub fn set_project(&mut self, host: Arc<dyn Host>, root: Option<String>, cx: &mut Context<Self>) {
        if self.picker.root != root {
            self.picker.index = Arc::default();
            self.picker.at = None;
            self.picker.groups.clear();
        }
        self.picker.host = Some(host);
        self.picker.root = root;
        cx.notify();
    }

    /// Where `@` gets the open terminals, asked each time the list changes.
    pub fn set_terminals(
        &mut self,
        open: impl Fn(&gpui_kit::App) -> Vec<mention::OpenTerminal> + 'static,
    ) {
        self.picker.terminals = Some(std::rc::Rc::new(open));
    }

    /// The files the side panel has open, which a bare `@` lists first.
    pub fn set_open_files(&mut self, paths: Vec<String>) {
        self.picker.open_files = paths;
    }

    /// The paths the open chat's calls read or changed, newest first.
    pub fn set_chat_files(&mut self, paths: Vec<String>) {
        self.picker.in_chat = paths;
    }

    /// Follow the caret: open, narrow or close the list.
    pub(crate) fn refresh_picker(&mut self, cx: &mut Context<Self>) {
        let found = {
            let state = self.input.read(cx);
            let text = state.value();
            let caret = state.cursor();
            mention::trigger(&text, caret)
                .filter(|_| state.selected_range().is_empty() && self.picker.root.is_some())
                // A pill's own `@` is not somebody typing one.
                .filter(|(at, _)| !state.tokens().iter().any(|t| t.range().contains(at)))
                .map(|(at, query)| (at, query.to_string()))
        };
        if found == self.picker.at {
            return;
        }
        if found.is_some() && found == self.picker.dismissed {
            return;
        }
        let opening = self.picker.at.is_none() && found.is_some();
        self.picker.at = found;
        self.picker.dismissed = None;
        if self.picker.at.is_none() {
            self.picker.groups.clear();
            self.picker.search = None;
            cx.notify();
            return;
        }
        if opening {
            // The old list serves while a fresh one is read.
            self.load_files(cx);
        }
        self.search_files(cx);
    }

    fn load_files(&mut self, cx: &mut Context<Self>) {
        let (Some(host), Some(root)) = (self.picker.host.clone(), self.picker.root.clone()) else {
            return;
        };
        self.picker.load = Some(cx.spawn(async move |this, cx| {
            let answer = host.call("explorer_list_files", json!({ "root": root })).await;
            let index = match answer {
                Ok(list) => Ok(cx.background_spawn(async move { index_of(&list) }).await),
                Err(error) => Err(error),
            };
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                if this.picker.root.as_deref() != Some(root.as_str()) {
                    return;
                }
                match index {
                    Ok(index) => {
                        this.picker.index = Arc::new(index);
                        this.picker.error = None;
                        this.search_files(cx);
                    }
                    Err(error) => this.picker.error = Some(error),
                }
                cx.notify();
            });
        }));
    }

    /// Rank off the drawing thread.
    fn search_files(&mut self, cx: &mut Context<Self>) {
        let Some((_, query)) = self.picker.at.clone() else { return };
        let index = self.picker.index.clone();
        let open = self.picker.open_files.clone();
        let in_chat = self.picker.in_chat.clone();
        let root = self.picker.root.clone().unwrap_or_default();
        let terminals = self.picker.terminals.as_ref().map(|open| open(cx)).unwrap_or_default();
        self.picker.search = Some(cx.spawn(async move |this, cx| {
            let groups = cx
                .background_spawn(async move {
                    let mut groups = mention::groups(&index, &query, &open, &in_chat, &root);
                    mention::add_terminals(&mut groups, &query, &terminals);
                    groups
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.picker.groups = groups;
                this.picker.selected = 0;
                this.picker.scroll.scroll_to_item(0);
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Put row `row` in place of the typed `@query`, as a pill.
    pub(crate) fn pick(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((at, query)) = self.picker.at.clone() else { return };
        let Some(entry) = self.picker.groups.iter().flat_map(|g| &g.rows).nth(row).map(|r| r.entry.clone()) else {
            return;
        };
        let token = match &entry.terminal {
            Some(id) => InlineToken::new(format!("term:{id}"), format!("@terminal:{id}")),
            None => {
                let kind = if entry.folder { "dir" } else { "file" };
                InlineToken::new(format!("{kind}:{}", entry.rel), format!("@{}", entry.rel))
            }
        }
        .with_label(entry.name().to_string());
        let range = at..at + 1 + query.len();
        let outcome = self.input.update(cx, |input, cx| {
            input.replace_range_with_token(range, token, window, cx)?;
            input.insert(" ", window, cx);
            Ok::<_, gpui_kit::component::input::InlineTokenError>(())
        });
        if let Err(error) = outcome {
            self.picker.error = Some(format!("That path cannot be added: {error:?}"));
        }
        self.picker.at = None;
        self.picker.groups.clear();
        cx.notify();
    }
}

/// `explorer_list_files`' answer: `{ files: [relative path], truncated }`.
fn index_of(list: &Value) -> Index {
    let files = list["files"].as_array().map(Vec::as_slice).unwrap_or_default();
    Index::new(files.iter().filter_map(Value::as_str).map(str::to_string))
}
