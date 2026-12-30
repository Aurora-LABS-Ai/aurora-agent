//! What the chat list holds: projects, their chats, what is folded and in what
//! order. No drawing here. Every row it gives is one height, so opening a group
//! grows downward and never moves the row that was clicked.

use std::collections::{HashMap, HashSet};

use aurora_chat_model::{ChatSummary, Project};
use chrono::{DateTime, Utc};

use crate::age;
use crate::archive::{self, Archived};

/// Chats shown under an open project before "Show N more".
pub const PREVIEW: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Sort {
    #[default]
    Recent,
    Name,
    Oldest,
}

impl Sort {
    pub fn label(self) -> &'static str {
        match self {
            Sort::Recent => "Recent",
            Sort::Name => "Name",
            Sort::Oldest => "Oldest",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Sort::Recent => Sort::Name,
            Sort::Name => Sort::Oldest,
            Sort::Oldest => Sort::Recent,
        }
    }
}

pub struct Group {
    pub project: Project,
    pub chats: Vec<ChatSummary>,
    /// Its chats have been read.
    pub loaded: bool,
    pub open: bool,
    /// All chats shown, not only the first five.
    pub grown: bool,
    /// Shown together at the bottom of the list, not under the project.
    pub archived: Vec<Archived>,
}

/// Aurora Chat's chats have no project: one group with no folder holds them,
/// so that a chat is found the same way on both sides.
impl Default for Group {
    fn default() -> Self {
        Self {
            project: Project {
                root: String::new(),
                name: "Aurora Chat".into(),
            },
            chats: Vec::new(),
            loaded: false,
            open: true,
            grown: false,
            archived: Vec::new(),
        }
    }
}

impl Group {
    /// The chats a list shows. A new chat is not one of them until something is
    /// sent in it: until then it is the empty page, and a row for it stayed
    /// behind when another chat was opened (Alvan, 2026-12-28).
    pub fn listed(&self) -> impl Iterator<Item = &ChatSummary> {
        self.chats
            .iter()
            .filter(|chat| !chat.updated_at.is_empty() || !chat.title.eq_ignore_ascii_case("new chat"))
    }

    /// The newest written chat's stamp; empty when there is none.
    fn moved(&self) -> &str {
        self.chats
            .iter()
            .map(|chat| chat.updated_at.as_str())
            .max()
            .unwrap_or("")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Project {
        root: String,
        name: String,
        open: bool,
        running: bool,
        unseen: bool,
        /// The open chat is one of this project's.
        active: bool,
        count: usize,
        age: Option<String>,
        stale: bool,
        /// Kept at the top of the list.
        pinned: bool,
    },
    Chat {
        id: String,
        title: String,
        running: bool,
        unseen: bool,
        active: bool,
        age: Option<String>,
        pinned: bool,
    },
    /// A heading over rows that belong to no one project ("Pinned").
    Heading(&'static str),
    /// Aurora Chat's day heading ("Today"); a click folds it.
    DayGroup {
        id: &'static str,
        label: &'static str,
        open: bool,
    },
    /// `hidden` is 0 when the group is grown and can be shortened again.
    More {
        root: String,
        hidden: usize,
    },
    Note(&'static str),
    ArchivedHeading {
        count: usize,
        open: bool,
    },
    Archived {
        id: String,
        title: String,
        /// "project · deletes in 3d"
        note: String,
        active: bool,
    },
}

/// What the rows depend on besides the rail itself.
pub struct View<'a> {
    pub query: &'a str,
    pub selected: Option<&'a str>,
    /// Chat id → running turn.
    pub running: &'a HashMap<String, String>,
    /// Chats that finished while another was open.
    pub unseen: &'a HashSet<String>,
    /// Pinned chats are listed on top, not under their project.
    pub pinned: &'a HashSet<String>,
    pub now: DateTime<Utc>,
}

#[derive(Default)]
pub struct Rail {
    pub groups: Vec<Group>,
    /// Aurora Chat's side; never among the project rows.
    pub aurora: Group,
    pub sort: Sort,
    pub archived_open: bool,
    /// Project folder to whether it was unfolded when the window last closed.
    pub left_open: std::collections::BTreeMap<String, bool>,
    /// Folders of the pinned projects (`project_pins.rs`).
    pub pinned_projects: Vec<String>,
}

/// The engine saves a chat's name when its first reply ends; until then a
/// reread says "New Chat". The name taken from the message stays.
fn keep_names(old: &[ChatSummary], read: &mut [ChatSummary]) {
    for chat in read.iter_mut().filter(|chat| chat.title == "New Chat") {
        let named = old
            .iter()
            .find(|was| was.id == chat.id && !was.title.eq_ignore_ascii_case("new chat"));
        if let Some(was) = named {
            chat.title = was.title.clone();
        }
    }
}

/// Path equality independent of slashes, case, and trailing separators.
fn same_root(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_lowercase();
    norm(a) == norm(b)
}

impl Rail {
    /// Add projects not listed yet. The very first starts open.
    pub fn add_projects(&mut self, projects: Vec<Project>) {
        for project in projects {
            if self.groups.iter().any(|g| same_root(&g.project.root, &project.root)) {
                continue;
            }
            // As it was left; else only the first is unfolded.
            let open = self
                .left_open
                .iter()
                .find(|(root, _)| same_root(root, &project.root))
                .map(|(_, &open)| open)
                .unwrap_or(self.groups.is_empty());
            self.groups.push(Group {
                project,
                chats: Vec::new(),
                loaded: false,
                open,
                grown: false,
                archived: Vec::new(),
            });
        }
    }

    fn group_mut(&mut self, root: &str) -> Option<&mut Group> {
        self.groups.iter_mut().find(|group| same_root(&group.project.root, root))
    }

    /// Replace a project's chats, keeping a new chat the engine has not
    /// written yet.
    pub fn set_chats(&mut self, root: &str, mut chats: Vec<ChatSummary>) {
        let Some(group) = self.group_mut(root) else {
            return;
        };
        if let Some(draft) = group.chats.iter().find(|chat| chat.updated_at.is_empty()) {
            if !chats.iter().any(|chat| chat.id == draft.id) {
                chats.insert(0, draft.clone());
            }
        }
        keep_names(&group.chats, &mut chats);
        group.chats = chats;
        group.loaded = true;
    }

    /// Put an unwritten chat at the top of its project, replacing any other.
    pub fn add_draft(&mut self, root: &str, draft: ChatSummary) {
        for group in &mut self.groups {
            group.chats.retain(|chat| !chat.updated_at.is_empty());
        }
        if let Some(group) = self.group_mut(root) {
            group.chats.insert(0, draft);
            group.open = true;
        }
    }

    /// Aurora Chat's chats as read, keeping an unwritten one on top.
    pub fn set_aurora_chats(&mut self, mut chats: Vec<ChatSummary>) {
        if let Some(draft) = self.aurora.chats.iter().find(|chat| chat.updated_at.is_empty()) {
            if !chats.iter().any(|chat| chat.id == draft.id) {
                chats.insert(0, draft.clone());
            }
        }
        keep_names(&self.aurora.chats, &mut chats);
        self.aurora.chats = chats;
        self.aurora.loaded = true;
    }

    pub fn add_aurora_draft(&mut self, draft: ChatSummary) {
        self.aurora.chats.retain(|chat| !chat.updated_at.is_empty());
        self.aurora.chats.insert(0, draft);
    }

    pub fn is_aurora(&self, chat_id: &str) -> bool {
        self.aurora.chats.iter().any(|chat| chat.id == chat_id)
    }

    /// The engine has written this chat.
    pub fn written(&mut self, chat_id: &str, now: DateTime<Utc>) {
        for chat in self
            .groups
            .iter_mut()
            .chain(std::iter::once(&mut self.aurora))
            .flat_map(|group| &mut group.chats)
        {
            if chat.id == chat_id && chat.updated_at.is_empty() {
                chat.updated_at = now.to_rfc3339();
            }
        }
    }

    /// A first message names its chat at once; the engine's own title replaces
    /// this when the list is read again. Returns the name given.
    pub fn name_draft(&mut self, chat_id: &str, message: &str) -> Option<String> {
        let words: Vec<&str> = message.split_whitespace().take(6).collect();
        if words.is_empty() {
            return None;
        }
        let mut name: String = words.join(" ").chars().take(50).collect();
        if message.split_whitespace().nth(6).is_some() {
            name.push('…');
        }
        let chat = self
            .groups
            .iter_mut()
            .chain(std::iter::once(&mut self.aurora))
            .flat_map(|group| &mut group.chats)
            .find(|chat| chat.id == chat_id && chat.updated_at.is_empty())?;
        chat.title = name.clone();
        Some(name)
    }

    pub fn find(&self, chat_id: &str) -> Option<(&Project, &ChatSummary)> {
        self.groups
            .iter()
            .chain(std::iter::once(&self.aurora))
            .find_map(|group| {
                let chat = group
                    .chats
                    .iter()
                    .chain(group.archived.iter().map(|old| &old.chat))
                    .find(|chat| chat.id == chat_id)?;
                Some((&group.project, chat))
            })
    }

    pub fn set_archived(&mut self, root: &str, archived: Vec<Archived>) {
        if let Some(group) = self.group_mut(root) {
            group.archived = archived;
        }
    }

    /// The heading and, when open, the archived chats of every project,
    /// newest archived first.
    fn archived_rows(&self, view: &View, holds: &dyn Fn(&str) -> bool, searching: bool) -> Vec<Row> {
        let mut all: Vec<(&Project, &Archived)> = self
            .groups
            .iter()
            .flat_map(|group| group.archived.iter().map(move |old| (&group.project, old)))
            .filter(|(project, old)| !searching || holds(&old.chat.title) || holds(&project.name))
            .collect();
        if all.is_empty() {
            return Vec::new();
        }
        all.sort_by(|a, b| b.1.at.cmp(&a.1.at));
        let open = self.archived_open || searching;
        let mut rows = vec![Row::ArchivedHeading { count: all.len(), open }];
        if open {
            rows.extend(all.into_iter().map(|(project, old)| Row::Archived {
                id: old.chat.id.clone(),
                title: old.chat.title.clone(),
                note: format!("{} · {}", project.name, archive::time_left(&old.at, view.now)),
                active: Some(old.chat.id.as_str()) == view.selected,
            }));
        }
        rows
    }

    pub fn toggle(&mut self, root: &str) {
        if let Some(group) = self.group_mut(root) {
            group.open = !group.open;
        }
    }

    pub fn any_open(&self) -> bool {
        self.groups.iter().any(|group| group.open)
    }

    pub fn set_all_open(&mut self, open: bool) {
        for group in &mut self.groups {
            group.open = open;
        }
    }

    pub fn grow(&mut self, root: &str) {
        if let Some(group) = self.group_mut(root) {
            group.grown = !group.grown;
        }
    }

    fn ordered(&self) -> Vec<&Group> {
        let mut groups: Vec<&Group> = self.groups.iter().collect();
        match self.sort {
            Sort::Recent => groups.sort_by(|a, b| b.moved().cmp(a.moved())),
            Sort::Oldest => groups.sort_by(|a, b| a.moved().cmp(b.moved())),
            Sort::Name => groups.sort_by_key(|group| group.project.name.to_lowercase()),
        }
        // Stable: pinned ones first, each part in the order chosen.
        groups.sort_by_key(|group| !self.is_pinned_project(&group.project.root));
        groups
    }

    pub fn is_pinned_project(&self, root: &str) -> bool {
        self.pinned_projects.iter().any(|pinned| same_root(pinned, root))
    }

    pub fn toggle_pin(&mut self, root: &str) {
        if self.is_pinned_project(root) {
            self.pinned_projects.retain(|pinned| !same_root(pinned, root));
        } else {
            self.pinned_projects.push(root.to_string());
        }
    }

    /// The rows on screen. A search opens every group that has an answer and
    /// hides the rest; its words match in any order, and a project's name
    /// finds all its chats.
    pub fn rows(&self, view: &View) -> Vec<Row> {
        let words: Vec<String> = view.query.split_whitespace().map(str::to_lowercase).collect();
        let searching = !words.is_empty();
        let holds = |text: &str| {
            let text = text.to_lowercase();
            words.iter().all(|word| text.contains(word))
        };
        let chat_row = |chat: &ChatSummary| Row::Chat {
            id: chat.id.clone(),
            title: chat.title.clone(),
            running: view.running.contains_key(&chat.id),
            unseen: view.unseen.contains(&chat.id),
            active: Some(chat.id.as_str()) == view.selected,
            age: age::compact(&chat.updated_at, view.now),
            pinned: view.pinned.contains(&chat.id),
        };
        let mut rows = Vec::new();
        let pinned: Vec<Row> = self
            .ordered()
            .into_iter()
            .flat_map(Group::listed)
            .filter(|chat| view.pinned.contains(&chat.id))
            .filter(|chat| !searching || holds(&chat.title))
            .map(chat_row)
            .collect();
        if !pinned.is_empty() {
            rows.push(Row::Heading("Pinned"));
            rows.extend(pinned);
        }
        for group in self.ordered() {
            let named = searching && holds(&group.project.name);
            let chats: Vec<&ChatSummary> = group
                .listed()
                .filter(|chat| !view.pinned.contains(&chat.id))
                .filter(|chat| !searching || named || holds(&chat.title))
                .collect();
            if searching && chats.is_empty() {
                continue;
            }
            let open = searching || group.open;
            let moved = group.moved();
            rows.push(Row::Project {
                root: group.project.root.clone(),
                name: group.project.name.clone(),
                open,
                running: group.chats.iter().any(|c| view.running.contains_key(&c.id)),
                unseen: group.chats.iter().any(|c| view.unseen.contains(&c.id)),
                active: group.chats.iter().any(|c| Some(c.id.as_str()) == view.selected),
                count: chats.len(),
                age: age::compact(moved, view.now),
                stale: age::is_stale(moved, view.now),
                pinned: self.is_pinned_project(&group.project.root),
            });
            if !open {
                continue;
            }
            if chats.is_empty() {
                rows.push(Row::Note(if group.loaded {
                    "No chats."
                } else {
                    "Reading chats…"
                }));
                continue;
            }
            let shown = if searching || group.grown {
                chats.len()
            } else {
                chats.len().min(PREVIEW)
            };
            rows.extend(chats[..shown].iter().map(|chat| chat_row(chat)));
            if !searching && chats.len() > PREVIEW {
                rows.push(Row::More {
                    root: group.project.root.clone(),
                    hidden: chats.len() - shown,
                });
            }
        }
        rows.extend(self.archived_rows(view, &holds, searching));
        if searching && rows.is_empty() {
            rows.push(Row::Note("No chats match."));
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: &str, title: &str) -> ChatSummary {
        ChatSummary {
            id: id.into(),
            title: title.into(),
            updated_at: "2026-01-01T00:00:00+00:00".into(),
        }
    }

    fn project(root: &str, name: &str) -> Project {
        Project {
            root: root.into(),
            name: name.into(),
        }
    }

    fn rail(chats: usize) -> Rail {
        let mut rail = Rail::default();
        rail.add_projects(vec![project("r", "Lantern")]);
        rail.set_chats(
            "r",
            (0..chats).map(|i| chat(&i.to_string(), &format!("fix the export {i}"))).collect(),
        );
        rail
    }

    fn rows(rail: &Rail, query: &str) -> Vec<Row> {
        rail.rows(&View {
            query,
            selected: None,
            running: &HashMap::new(),
            unseen: &HashSet::new(),
            pinned: &HashSet::new(),
            now: Utc::now(),
        })
    }

    #[test]
    fn a_pinned_chat_is_on_top_and_not_listed_twice() {
        let rail = rail(3);
        let pinned = HashSet::from(["1".to_string()]);
        let rows = rail.rows(&View {
            query: "",
            selected: None,
            running: &HashMap::new(),
            unseen: &HashSet::new(),
            pinned: &pinned,
            now: Utc::now(),
        });
        assert_eq!(rows[0], Row::Heading("Pinned"));
        assert!(matches!(&rows[1], Row::Chat { id, .. } if id == "1"));
        assert_eq!(chat_rows(&rows), 3);
    }

    fn chat_rows(rows: &[Row]) -> usize {
        rows.iter().filter(|row| matches!(row, Row::Chat { .. })).count()
    }

    #[test]
    fn five_chats_then_show_more() {
        let mut rail = rail(8);
        let shown = rows(&rail, "");
        assert_eq!(chat_rows(&shown), 5);
        assert_eq!(shown.last(), Some(&Row::More { root: "r".into(), hidden: 3 }));
        rail.grow("r");
        assert_eq!(chat_rows(&rows(&rail, "")), 8);
    }

    #[test]
    fn a_folded_project_shows_only_its_row() {
        let mut rail = rail(3);
        rail.toggle("r");
        assert_eq!(rows(&rail, "").len(), 1);
    }

    #[test]
    fn search_takes_words_in_any_order_and_a_project_name() {
        let rail = rail(8);
        assert_eq!(chat_rows(&rows(&rail, "export fix 7")), 1);
        assert_eq!(chat_rows(&rows(&rail, "lantern")), 8);
        assert_eq!(rows(&rail, "nothing"), vec![Row::Note("No chats match.")]);
    }

    #[test]
    fn an_unwritten_chat_survives_a_reread() {
        let mut rail = rail(1);
        let mut draft = chat("new", "New chat");
        draft.updated_at.clear();
        rail.add_draft("r", draft);
        rail.set_chats("r", vec![chat("0", "one")]);
        assert_eq!(rail.find("new").map(|(_, c)| c.title.as_str()), Some("New chat"));
    }

    /// No row while nothing was sent in it; one the moment its first words go.
    #[test]
    fn an_empty_new_chat_has_no_row_until_something_is_sent() {
        let count = |rail: &Rail| match &rows(rail, "")[0] {
            Row::Project { count, .. } => *count,
            other => panic!("{other:?}"),
        };
        let mut rail = rail(2);
        let mut draft = chat("new", "New chat");
        draft.updated_at.clear();
        rail.add_draft("r", draft.clone());
        assert_eq!((chat_rows(&rows(&rail, "")), count(&rail)), (2, 2));
        assert_eq!(chat_rows(&rows(&rail, "new")), 0);
        rail.name_draft("new", "explain the tides");
        assert_eq!((chat_rows(&rows(&rail, "")), count(&rail)), (3, 3));
        // Sent with pictures alone it has no words to be named by.
        rail.add_draft("r", draft);
        rail.written("new", Utc::now());
        assert_eq!(chat_rows(&rows(&rail, "")), 3);
    }

    #[test]
    fn a_running_new_chat_keeps_the_name_from_its_message() {
        let mut rail = rail(0);
        let mut draft = chat("new", "New chat");
        draft.updated_at.clear();
        rail.add_draft("r", draft);
        rail.name_draft("new", "explain the tides");
        rail.written("new", Utc::now());
        rail.set_chats("r", vec![chat("new", "New Chat")]);
        assert_eq!(rail.find("new").map(|(_, c)| c.title.as_str()), Some("explain the tides"));
        // The engine's own name, once saved, replaces it.
        rail.set_chats("r", vec![chat("new", "Tides")]);
        assert_eq!(rail.find("new").map(|(_, c)| c.title.as_str()), Some("Tides"));
    }

    #[test]
    fn a_pinned_project_leads_whatever_the_order() {
        let mut rail = rail(1);
        rail.add_projects(vec![project(r"E:\Zed", "Zed")]);
        rail.sort = Sort::Name;
        rail.toggle_pin("e:/zed/");
        let first = |rail: &Rail| match &rows(rail, "")[0] {
            Row::Project { name, pinned, .. } => (name.clone(), *pinned),
            other => panic!("{other:?}"),
        };
        assert_eq!(first(&rail), ("Zed".to_string(), true));
        rail.toggle_pin(r"E:\Zed");
        assert_eq!(first(&rail), ("Lantern".to_string(), false));
    }

    #[test]
    fn sort_by_name() {
        let mut rail = rail(1);
        rail.add_projects(vec![project("a", "Alpha")]);
        rail.sort = Sort::Name;
        assert!(matches!(&rows(&rail, "")[0], Row::Project { name, .. } if name == "Alpha"));
    }

    #[test]
    fn normalized_paths_do_not_duplicate_projects() {
        let mut rail = Rail::default();
        rail.add_projects(vec![project(r"E:\Work\Aurora", "Aurora")]);
        rail.add_projects(vec![project("e:/work/aurora/", "Aurora")]);
        assert_eq!(rail.groups.len(), 1);
        rail.set_chats("e:/work/aurora", vec![chat("c1", "Hello")]);
        assert_eq!(rail.groups[0].chats.len(), 1);
    }
}
