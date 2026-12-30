//! The Files page owns all async tasks; the dock retains only navigation state.
mod commands;
pub mod index;
mod tree;
mod view;
use crate::Dock;
use aurora_host::Host;
use aurora_theme as theme;
use aurora_ui as ui;
use commands::Project;
use gpui_kit::*;
use index::Index;
use serde::Deserialize;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

#[derive(Deserialize)]
struct Entry {
    name: String,
    path: String,
    is_dir: bool,
    is_file: bool,
}
struct Row {
    node: Arc<Entry>,
    depth: usize,
    hint: Option<&'static str>,
}
#[derive(Default)]
pub(crate) struct Bookmark {
    open: HashSet<String>,
    query: String,
    top: usize,
    /// The file last opened or clicked.
    chosen: Option<String>,
    /// The row the keyboard is on.
    cursor: Option<String>,
    /// A file opened from elsewhere, to unfold down to.
    pub(crate) reveal: Option<String>,
}
pub struct Files {
    project: Project,
    dock: WeakEntity<Dock>,
    bookmark: Rc<RefCell<Bookmark>>,
    editor: bool,
    terminal: bool,
    search: Entity<ui::InputState>,
    _input: Subscription,
    tree: HashMap<String, Vec<Arc<Entry>>>,
    requests: HashMap<String, Task<()>>,
    git: HashMap<String, String>,
    /// Each folder with changes inside, and the strongest of them.
    inside: HashMap<String, String>,
    typed: tree::Typed,
    /// The tree's width, to know whether a name is cut.
    width: Pixels,
    git_request: Option<Task<()>>,
    _watch: Option<Task<()>>,
    index: Option<Arc<Index>>,
    index_request: Option<Task<()>>,
    ranking: Option<Task<()>>,
    issues: HashMap<String, String>,
    flat: Vec<Row>,
    scroll: UniformListScrollHandle,
    restore: bool,
    /// The row whose menu was opened, while the pointer is still on it.
    menu_on: Option<String>,
    tree_focus: FocusHandle,
}
impl Files {
    pub(crate) fn new(
        host: Arc<dyn Host>,
        root: String,
        dock: WeakEntity<Dock>,
        bookmark: Rc<RefCell<Bookmark>>,
        editor: bool,
        terminal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Filter files"));
        let query = bookmark.borrow().query.clone();
        if !query.is_empty() {
            search.update(cx, |s, cx| s.set_value(query, window, cx));
        }
        let input = cx.subscribe_in(&search, window, |s, field, event, w, cx| match event {
            ui::InputEvent::Change => {
                let query = field.read(cx).value().to_string();
                let was_search = s.filtering();
                if !was_search {
                    let top = s.top();
                    s.bookmark.borrow_mut().top = top;
                }
                s.bookmark.borrow_mut().query = query;
                s.scroll = UniformListScrollHandle::new();
                s.restore = !s.filtering();
                s.update_results(cx);
            }
            ui::InputEvent::PressEnter { .. } if s.filtering() => {
                if let Some(item) = s.flat.first() {
                    s.open(item.node.clone(), w, cx);
                }
            }
            _ => {}
        });
        let mut s = Self {
            project: Project { host, root },
            dock,
            bookmark,
            editor,
            terminal,
            search,
            _input: input,
            tree: HashMap::new(),
            requests: HashMap::new(),
            git: HashMap::new(),
            inside: HashMap::new(),
            typed: Default::default(),
            width: px(0.),
            git_request: None,
            _watch: None,
            index: None,
            index_request: None,
            ranking: None,
            issues: HashMap::new(),
            flat: vec![],
            scroll: UniformListScrollHandle::new(),
            restore: true,
            menu_on: None,
            tree_focus: cx.focus_handle().tab_stop(true),
        };
        if !s.project.root.is_empty() {
            s.watch(cx);
            s.refresh(cx);
        }
        s
    }
    fn filtering(&self) -> bool {
        !self.bookmark.borrow().query.trim().is_empty()
    }
    pub fn count(&self) -> usize {
        self.flat.len()
    }
    pub fn expand(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.bookmark.borrow_mut().open.insert(path.to_owned()) {
            self.load(path.into(), cx);
            self.flatten();
            cx.notify();
        }
    }
    /// The first row on screen. Worked out from the offset: the list's own
    /// `logical_scroll_top_index` stays 0 for a uniform list, which lays out
    /// only the rows it shows.
    pub fn top(&self) -> usize {
        let state = self.scroll.0.borrow();
        if let Some(pending) = &state.deferred_scroll_to_item {
            return pending.item_index;
        }
        let Some(size) = state.last_item_size else {
            return 0;
        };
        let row = size.contents.height / (self.flat.len().max(1) as f32);
        if row <= px(0.) {
            return 0;
        }
        (-state.base_handle.offset().y / row) as usize
    }
    pub fn path(&self, i: usize) -> Option<&str> {
        self.flat.get(i).map(|r| r.node.path.as_str())
    }
    pub fn mark(&self, path: &str) -> Option<&str> {
        let rel = path
            .strip_prefix(&self.project.root)
            .unwrap_or(path)
            .trim_start_matches(['/', '\\']);
        self.git.get(&rel.replace('\\', "/")).map(String::as_str)
    }
    /// Hand a path to Windows. A failure shows in the tab.
    fn ask_desktop(&mut self, command: &'static str, path: String, cx: &mut Context<Self>) {
        let host = self.project.host.clone();
        cx.spawn(async move |this, cx| {
            let answer = host.call(command, serde_json::json!({ "path": path })).await;
            let _ = this.update(cx, |s, cx| {
                match answer {
                    Ok(_) => s.issues.remove("desktop"),
                    Err(error) => s.issues.insert("desktop".into(), error),
                };
                cx.notify();
            });
        })
        .detach();
    }
    fn watch(&mut self, cx: &mut Context<Self>) {
        let p = self.project.clone();
        let events = p.host.events("fs-changed");
        self._watch = Some(cx.spawn(async move |this, cx| {
            if let Err(e) = p.watch().await {
                let _ = this.update(cx, |s, cx| {
                    s.issues.insert("watch".into(), e);
                    cx.notify();
                });
            }
            while let Ok(first) = events.recv().await {
                if first["kind"] == "access" {
                    continue;
                }
                cx.background_executor().timer(theme::motion::FAST).await;
                let mut dirs = HashSet::new();
                for event in
                    std::iter::once(first).chain(std::iter::from_fn(|| events.try_recv().ok()))
                {
                    if event["kind"] == "access" {
                        continue;
                    }
                    for path in event["paths"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|s| s.as_str())
                    {
                        if let Some((parent, _)) = path.rsplit_once(['/', '\\']) {
                            dirs.insert(parent.replace('\\', "/"));
                        }
                    }
                }
                if this
                    .update(cx, |s, cx| {
                        let changed = s
                            .tree
                            .keys()
                            .filter(|d| dirs.contains(&d.replace('\\', "/")))
                            .cloned()
                            .collect::<Vec<_>>();
                        for d in changed {
                            s.load(d, cx);
                        }
                        s.refresh_git(cx);
                        s.invalidate_index(cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
    fn refresh_git(&mut self, cx: &mut Context<Self>) {
        let p = self.project.clone();
        self.git_request = Some(cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { p.git().await }).await;
            let _ = this.update(cx, |s, cx| {
                match result {
                    Ok((marks, inside)) => {
                        s.git = marks;
                        s.inside = inside;
                        s.issues.remove("git");
                    }
                    Err(e) => {
                        s.issues.insert("git".into(), e);
                    }
                }
                cx.notify();
            });
        }));
    }
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.load(self.project.root.clone(), cx);
        let folders = self.bookmark.borrow().open.clone();
        for path in folders {
            self.load(path, cx);
        }
        self.refresh_git(cx);
        self.invalidate_index(cx);
    }
    fn load(&mut self, path: String, cx: &mut Context<Self>) {
        let p = self.project.clone();
        let dir = path.clone();
        let key = path.clone();
        let task = cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { p.list(&dir).await }).await;
            let _ = this.update(cx, |s, cx| {
                s.requests.remove(&path);
                match result {
                    Err(e) => {
                        s.issues.insert(path, e);
                    }
                    Ok(rows) => {
                        s.issues.remove(&path);
                        if let Some(old) = s.tree.get(&path) {
                            let keep = rows
                                .iter()
                                .filter(|r| r.is_dir)
                                .map(|r| &r.path)
                                .collect::<HashSet<_>>();
                            let removed = old
                                .iter()
                                .filter(|r| r.is_dir && !keep.contains(&r.path))
                                .map(|r| r.path.clone())
                                .collect::<Vec<_>>();
                            for dir in removed {
                                s.prune(&dir);
                            }
                        }
                        s.tree.insert(path, rows);
                    }
                }
                if !s.filtering() {
                    s.flatten();
                    s.follow_reveal(cx);
                }
                cx.notify();
            });
        });
        self.requests.insert(key, task);
    }
    fn prune(&mut self, dir: &str) {
        let keep = |p: &str| {
            p != dir
                && !p
                    .strip_prefix(dir)
                    .is_some_and(|tail| tail.starts_with(['/', '\\']))
        };
        self.tree.retain(|p, _| keep(p));
        self.requests.retain(|p, _| keep(p));
        self.issues.retain(|p, _| keep(p));
        self.bookmark.borrow_mut().open.retain(|p| keep(p));
    }
    fn flatten(&mut self) {
        let state = self.bookmark.borrow();
        let mut flat = Vec::new();
        let mut stack = self
            .tree
            .get(&self.project.root)
            .into_iter()
            .flatten()
            .rev()
            .map(|n| (n, 0))
            .collect::<Vec<_>>();
        while let Some((node, depth)) = stack.pop() {
            let mut hint = None;
            if node.is_dir && state.open.contains(&node.path) {
                match self.tree.get(&node.path) {
                    Some(children) if children.is_empty() => hint = Some("Empty"),
                    Some(children) => stack.extend(children.iter().rev().map(|c| (c, depth + 1))),
                    None => {
                        hint = Some(if self.issues.contains_key(&node.path) {
                            "Can't read folder"
                        } else {
                            "Loading…"
                        })
                    }
                }
            }
            flat.push(Row {
                node: node.clone(),
                depth,
                hint,
            });
        }
        self.flat = flat;
        if self.restore && !self.flat.is_empty() && self.requests.is_empty() {
            if state.top > 0 {
                self.scroll
                    .scroll_to_item_strict(state.top.min(self.flat.len() - 1), ScrollStrategy::Top);
            }
            self.restore = false;
        }
    }
    fn invalidate_index(&mut self, cx: &mut Context<Self>) {
        self.index = None;
        self.index_request = None;
        self.ranking = None;
        if self.filtering() {
            self.update_results(cx);
        }
    }
    fn update_results(&mut self, cx: &mut Context<Self>) {
        self.ranking = None;
        if !self.filtering() {
            self.flatten();
            cx.notify();
            return;
        }
        self.flat.clear();
        cx.notify();
        let Some(index) = self.index.clone() else {
            if self.index_request.is_some() {
                return;
            }
            let p = self.project.clone();
            self.index_request = Some(cx.spawn(async move |this, cx| {
                let result = cx.background_spawn(async move { p.index().await }).await;
                let _ = this.update(cx, |s, cx| {
                    s.index_request = None;
                    s.issues.remove("index");
                    match result {
                        Ok((index, truncated)) => {
                            s.index = Some(Arc::new(index));
                            if truncated {
                                s.issues.insert(
                                    "index".into(),
                                    "Only part of the project was indexed.".into(),
                                );
                            }
                            s.update_results(cx);
                        }
                        Err(e) => {
                            s.issues.insert("index".into(), e);
                            cx.notify();
                        }
                    }
                });
            }));
            return;
        };
        let query = self.bookmark.borrow().query.clone();
        self.ranking = Some(cx.spawn(async move |this, cx| {
            let results = cx
                .background_spawn(async move { index.search(&query) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.ranking = None;
                let root = s.project.root.trim_end_matches(['/', '\\']);
                s.flat = results
                    .into_iter()
                    .map(|relative| {
                        let name = relative
                            .rsplit(['/', '\\'])
                            .next()
                            .unwrap_or_default()
                            .to_owned();
                        let path = if root.contains('\\') {
                            format!("{root}\\{}", relative.replace('/', "\\"))
                        } else {
                            format!("{root}/{relative}")
                        };
                        Row {
                            node: Arc::new(Entry {
                                name,
                                path,
                                is_dir: false,
                                is_file: true,
                            }),
                            depth: 0,
                            hint: None,
                        }
                    })
                    .collect();
                cx.notify();
            });
        }));
    }
    fn open(&mut self, node: Arc<Entry>, window: &mut Window, cx: &mut Context<Self>) {
        if node.is_dir {
            if self.bookmark.borrow().open.contains(&node.path) {
                self.prune(&node.path);
            } else {
                self.bookmark.borrow_mut().open.insert(node.path.clone());
                self.load(node.path.clone(), cx);
            }
            self.flatten();
            cx.notify();
        } else if self.editor {
            self.bookmark.borrow_mut().chosen = Some(node.path.clone());
            let _ = self
                .dock
                .update(cx, |dock, cx| dock.open_file(&node.path, 1, 1, window, cx));
        }
    }
}
impl Drop for Files {
    fn drop(&mut self) {
        if !self.filtering() {
            self.bookmark.borrow_mut().top = self.top();
        }
    }
}
