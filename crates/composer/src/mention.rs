//! What the `@` picker lists (pure). A port of today's ranking
//! (`adapters/file-index.ts`) and grouping (`composer/mention-groups.ts`).

use std::collections::{BTreeSet, HashMap, HashSet};

/// Files listed under "In this chat".
const RECENT_LIMIT: usize = 6;
/// Files and folders listed once something is typed.
const FILE_LIMIT: usize = 40;
const FOLDER_LIMIT: usize = 8;
/// How spread a typed path's letters may be across a path, per letter.
const PATH_LETTERS_SPREAD: usize = 3;

/// A terminal tab the window has open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenTerminal {
    /// What the message carries (`@terminal:<id>`) and the agent reads.
    pub id: String,
    pub title: String,
    pub shell: String,
}

/// The "Terminals" group: all of them on a bare `@`, after the chat's files;
/// with a query, only those it names, ahead of the files.
pub fn add_terminals(groups: &mut Vec<Group>, query: &str, terminals: &[OpenTerminal]) {
    let q = query.trim().to_lowercase();
    let rows: Vec<Row> = terminals
        .iter()
        .filter(|t| {
            q.is_empty()
                || t.title.to_lowercase().contains(&q)
                || t.shell.to_lowercase().contains(&q)
                || "terminal".starts_with(&q)
        })
        .map(|t| {
            let mut entry = Entry::new(&t.title, false);
            // A title is not a path: all of it is the name.
            (entry.name_at, entry.lower_name_at) = (0, 0);
            entry.terminal = Some(t.id.clone());
            Row { entry, matches: Vec::new() }
        })
        .collect();
    if rows.is_empty() {
        return;
    }
    let at = if q.is_empty() {
        groups.iter().take_while(|g| g.label == "Open" || g.label == "In this chat").count()
    } else {
        0
    };
    groups.insert(at, Group { label: "Terminals", rows });
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Relative to the project, with `/`. A terminal's title.
    pub rel: String,
    pub folder: bool,
    /// Set when this row is a terminal, not a path.
    pub terminal: Option<String>,
    lower: String,
    /// Where the name starts in `rel` (and in `lower`).
    name_at: usize,
    lower_name_at: usize,
}

impl Entry {
    fn new(rel: &str, folder: bool) -> Self {
        let lower = rel.to_lowercase();
        Self {
            name_at: rel.rfind('/').map_or(0, |at| at + 1),
            lower_name_at: lower.rfind('/').map_or(0, |at| at + 1),
            rel: rel.to_string(),
            folder,
            terminal: None,
            lower,
        }
    }

    pub fn name(&self) -> &str {
        &self.rel[self.name_at..]
    }

    /// The folder it is in; empty at the top.
    pub fn parent(&self) -> &str {
        self.rel[..self.name_at].trim_end_matches('/')
    }
}

/// The project's files and the folders that hold them.
#[derive(Default)]
pub struct Index {
    files: Vec<Entry>,
    folders: Vec<Entry>,
}

impl Index {
    pub fn new(files: impl IntoIterator<Item = String>) -> Self {
        let files: Vec<Entry> = files.into_iter().map(|rel| Entry::new(&rel, false)).collect();
        let mut folders = BTreeSet::new();
        for file in &files {
            for (at, _) in file.rel.match_indices('/') {
                folders.insert(&file.rel[..at]);
            }
        }
        let folders = folders.into_iter().map(|rel| Entry::new(rel, true)).collect();
        Self { files, folders }
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

/// One row: the entry, and which characters of its name matched.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub entry: Entry,
    pub matches: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub label: &'static str,
    pub rows: Vec<Row>,
}

/// The picker's groups for `query`. Empty groups are left out. `open` are the
/// side panel's file tabs in their order; `in_chat` are paths this chat read or
/// changed, newest first. A bare `@` leads with both; a typed one searches
/// every file of the project.
pub fn groups(
    index: &Index,
    query: &str,
    open: &[String],
    in_chat: &[String],
    root: &str,
) -> Vec<Group> {
    let query = query.trim().to_lowercase().replace('\\', "/");
    let query = query.strip_prefix("./").unwrap_or(&query);
    let mut out = Vec::new();
    let mut add = |label, rows: Vec<Row>| {
        if !rows.is_empty() {
            out.push(Group { label, rows });
        }
    };
    if query.is_empty() {
        let open = project_files(index, open, root, usize::MAX);
        let mut recent = project_files(index, in_chat, root, usize::MAX);
        recent.retain(|row| open.iter().all(|o| o.entry.rel != row.entry.rel));
        recent.truncate(RECENT_LIMIT);
        add("Open", open);
        add("In this chat", recent);
        let mut top: Vec<&Entry> = index.folders.iter().filter(|f| !f.rel.contains('/')).collect();
        top.sort_by(|a, b| a.rel.to_lowercase().cmp(&b.rel.to_lowercase()));
        add("Project", top.into_iter().map(|e| Row { entry: e.clone(), matches: Vec::new() }).collect());
    } else {
        add("Files", rank(&index.files, query, FILE_LIMIT));
        add("Folders", rank(&index.folders, query, FOLDER_LIMIT));
    }
    out
}

/// Those of `paths` that are still files of the project, each once.
fn project_files(index: &Index, paths: &[String], root: &str, limit: usize) -> Vec<Row> {
    if paths.is_empty() {
        return Vec::new();
    }
    let by_rel: HashMap<&str, &Entry> = index.files.iter().map(|f| (f.lower.as_str(), f)).collect();
    let root = root.replace('\\', "/").trim_end_matches('/').to_lowercase() + "/";
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for path in paths {
        let path = path.trim().replace('\\', "/").to_lowercase();
        let path = path.strip_prefix("./").unwrap_or(&path);
        let path = path.strip_prefix(&root).unwrap_or(path);
        if let Some(entry) = by_rel.get(path) {
            if seen.insert(entry.rel.clone()) {
                out.push(Row { entry: (*entry).clone(), matches: Vec::new() });
            }
        }
        if out.len() == limit {
            break;
        }
    }
    out
}

/// How a name matched; lower is better.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Score {
    ExactName,
    NamePrefix,
    NameContains,
    FolderPrefix,
    PathContains,
    NameLetters,
    PathLetters,
}

/// Rank entries against a lower-case query, best first, at most `limit`.
pub fn rank(entries: &[Entry], query: &str, limit: usize) -> Vec<Row> {
    let path_query = query.contains('/');
    let length = query.chars().count();
    let mut found: Vec<(Score, usize, usize, &Entry, Vec<usize>)> = Vec::new();
    // What each is ordered by; only the best `limit` are then put in order.
    let mut order: Vec<(Score, usize, usize, usize)> = Vec::new();
    for entry in entries {
        let name = &entry.lower[entry.lower_name_at..];
        // Character positions of `part` found in the name.
        let run = |part: &str| {
            name.find(part).map_or_else(Vec::new, |at| {
                let from = name[..at].chars().count();
                (from..from + part.chars().count()).collect()
            })
        };
        let mut spread = 0;
        let (score, matches) = if path_query {
            let last = query.rsplit('/').next().unwrap_or_default();
            let lit = if last.is_empty() { Vec::new() } else { run(last) };
            if entry.lower.ends_with(query) {
                (Score::NamePrefix, lit)
            } else if entry.lower.contains(query) {
                (Score::PathContains, lit)
            } else {
                match letters_in_order(&entry.lower, query) {
                    Some(span) if span <= length * PATH_LETTERS_SPREAD => {
                        spread = span;
                        (Score::PathLetters, lit)
                    }
                    _ => continue,
                }
            }
        } else if name == query {
            (Score::ExactName, run(query))
        } else if name.starts_with(query) {
            (Score::NamePrefix, run(query))
        } else if name.contains(query) {
            (Score::NameContains, run(query))
        } else if entry.lower.split('/').any(|part| part.starts_with(query)) {
            (Score::FolderPrefix, Vec::new())
        } else if entry.lower.contains(query) {
            (Score::PathContains, Vec::new())
        } else {
            match letters_at_words(entry.name(), query) {
                Some(matches) => {
                    spread = matches.last().unwrap_or(&0) - matches.first().unwrap_or(&0);
                    (Score::NameLetters, matches)
                }
                None => continue,
            }
        };
        order.push((score, spread, entry.rel.len(), found.len()));
        found.push((score, spread, entry.rel.len(), entry, matches));
    }
    // A short list out of a big project: the rest is never sorted.
    if limit > 0 && limit < order.len() {
        order.select_nth_unstable(limit - 1);
        order.truncate(limit);
    }
    order.sort_unstable();
    order
        .into_iter()
        .take(limit)
        .map(|(.., at)| {
            let (.., entry, matches) = &found[at];
            Row { entry: (*entry).clone(), matches: matches.clone() }
        })
        .collect()
}

/// How spread out `query`'s characters are in `text`, in order.
fn letters_in_order(text: &str, query: &str) -> Option<usize> {
    let mut chars = text.chars().enumerate();
    let (mut first, mut last) = (None, 0);
    for wanted in query.chars().filter(|c| *c != '/') {
        let (at, _) = chars.find(|(_, c)| *c == wanted)?;
        first.get_or_insert(at);
        last = at;
    }
    Some(last - first?)
}

/// Whether `query` abbreviates the name the way people do: each letter starts
/// a word or follows the previous match (`agcomp` → AgentComposer).
fn letters_at_words(name: &str, query: &str) -> Option<Vec<usize>> {
    let name: Vec<char> = name.chars().collect();
    let query: Vec<char> = query.chars().collect();
    let starts = |i: usize| {
        i == 0 || {
            let (previous, this) = (name[i - 1], name[i]);
            "-_. ".contains(previous) || (this.is_uppercase() && previous.is_lowercase())
        }
    };
    // (letter, position) pairs that led nowhere.
    let mut dead = HashSet::new();
    fn walk(
        name: &[char],
        query: &[char],
        starts: &dyn Fn(usize) -> bool,
        dead: &mut HashSet<(usize, usize)>,
        letter: usize,
        from: usize,
    ) -> Option<Vec<usize>> {
        if letter == query.len() {
            return Some(Vec::new());
        }
        if dead.contains(&(letter, from)) {
            return None;
        }
        for i in from..name.len() {
            let follows = letter > 0 && i == from;
            let same = name[i].to_lowercase().next() == Some(query[letter]);
            if !same || !(follows || starts(i)) {
                continue;
            }
            if let Some(mut rest) = walk(name, query, starts, dead, letter + 1, i + 1) {
                rest.insert(0, i);
                return Some(rest);
            }
        }
        dead.insert((letter, from));
        None
    }
    walk(&name, &query, &starts, &mut dead, 0, 0)
}

/// The `@query` the caret sits at the end of: where the `@` is, and the query.
pub fn trigger(text: &str, caret: usize) -> Option<(usize, &str)> {
    let before = text.get(..caret)?;
    let at = before.rfind('@')?;
    let query = &before[at + 1..];
    let starts_word = before[..at].chars().next_back().is_none_or(|c| c.is_whitespace() || c == '(');
    (starts_word && query.chars().count() <= 48 && !query.contains(char::is_whitespace))
        .then_some((at, query))
}

#[cfg(test)]
mod tests;
