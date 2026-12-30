//! What a task changed on disk, read from its own transcript.
//!
//! `git diff` answers a different question: it shows every change in the
//! working tree, including the user's own and other tasks'. A task's
//! transcript holds exactly the edits its turn made, so the list here is
//! that task's and nothing else.
//!
//! Only Aurora's own file tools are counted (`file_edit`, `file_write`,
//! `delete_path`, `move_path`). A file changed by a shell command (a
//! formatter, a code generator, `git checkout`) does not appear, and the list
//! says so rather than implying it is complete.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use serde_json::Value;

use super::super::task::TaskEvent;

/// What happened to one path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Created,
    Modified,
    Deleted,
    /// Moved here from [`FileChange::from`].
    Moved,
}

/// One path the task changed, all its edits summed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileChange {
    pub path: String,
    pub kind: ChangeKind,
    /// `None` when the tool did not report it.
    pub added: Option<u64>,
    pub removed: Option<u64>,
    /// How many tool calls touched it.
    pub edits: u32,
    /// For a move: where it came from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

fn count(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(Value::as_u64)
}

/// Fold one edit into the per-path record.
fn add(
    out: &mut BTreeMap<String, FileChange>,
    path: String,
    kind: ChangeKind,
    added: Option<u64>,
    removed: Option<u64>,
) {
    let entry = out.entry(path.clone()).or_insert(FileChange {
        path,
        kind,
        added: Some(0),
        removed: Some(0),
        edits: 0,
        from: None,
    });
    entry.edits += 1;
    entry.added = entry.added.zip(added).map(|(a, b)| a + b);
    entry.removed = entry.removed.zip(removed).map(|(a, b)| a + b);
    // A file created and then edited stays "created"; anything deleted last
    // is "deleted".
    entry.kind = match (entry.kind, kind) {
        (_, ChangeKind::Deleted) => ChangeKind::Deleted,
        (ChangeKind::Created, _) => ChangeKind::Created,
        (_, next) => next,
    };
}

/// The files a `file_edit` call asked to change: each edit's own `path`, else
/// the call's `path`, else the `affected_paths` the runtime recorded.
fn edit_paths(input: &Value) -> Vec<String> {
    let top = text(input, "path");
    let mut paths: Vec<String> = Vec::new();
    if let Some(edits) = input.get("edits").and_then(Value::as_array) {
        for edit in edits {
            if let Some(path) = text(edit, "path").or_else(|| top.clone()) {
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
    }
    if paths.is_empty() {
        if let Some(path) = top {
            paths.push(path);
        }
    }
    if paths.is_empty() {
        if let Some(list) = input.get("affected_paths").and_then(Value::as_array) {
            paths.extend(list.iter().filter_map(Value::as_str).map(str::to_string));
        }
    }
    paths
}

/// `"linesAdded"` / `"linesRemoved"` for `path` in a result cut short: the
/// numbers that follow its `"path"` entry, before the next file's.
fn salvage_counts(content: &str, path: &str) -> (Option<u64>, Option<u64>) {
    let Ok(quoted) = serde_json::to_string(path) else {
        return (None, None);
    };
    let Some(start) = content.find(&format!("\"path\":{quoted}")) else {
        return (None, None);
    };
    let rest = &content[start + 8..];
    let entry = match rest.find("\"path\":") {
        Some(next) => &rest[..next],
        None => rest,
    };
    let number = |key: &str| -> Option<u64> {
        let at = entry.find(&format!("\"{key}\":"))? + key.len() + 3;
        let digits: String = entry[at..].chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    (number("linesAdded"), number("linesRemoved"))
}

/// Every path the task's file tools changed, sorted by path.
pub fn collect(events: &[TaskEvent]) -> Vec<FileChange> {
    let mut calls: HashMap<&str, (&str, &Value)> = HashMap::new();
    let mut out: BTreeMap<String, FileChange> = BTreeMap::new();

    for event in events {
        match event {
            TaskEvent::Tool { tool_use_id, name, input } => {
                calls.insert(tool_use_id.as_str(), (name.as_str(), input));
            }
            TaskEvent::ToolResult { tool_use_id, ok: true, content, .. } => {
                let Some((name, input)) = calls.get(tool_use_id.as_str()).copied() else {
                    continue;
                };
                let result: Value = serde_json::from_str(content).unwrap_or(Value::Null);
                if result.get("success").and_then(Value::as_bool) == Some(false) {
                    continue;
                }
                match name {
                    // A result cut before it reached the transcript is no longer
                    // JSON (a several-file edit carries every file's before and
                    // after, far past the cap). The call itself still says which
                    // files it changed; the counts are read from what survived.
                    "file_edit" if result.is_null() => {
                        for path in edit_paths(input) {
                            let (added, removed) = salvage_counts(content, &path);
                            add(&mut out, path, ChangeKind::Modified, added, removed);
                        }
                    }
                    "file_edit" => {
                        if let Some(files) = result.get("files").and_then(Value::as_array) {
                            for file in files {
                                if let Some(path) = text(file, "path") {
                                    add(&mut out, path, ChangeKind::Modified,
                                        count(file, "linesAdded"), count(file, "linesRemoved"));
                                }
                            }
                        } else if let Some(path) = text(&result, "path").or_else(|| text(input, "path")) {
                            add(&mut out, path, ChangeKind::Modified,
                                count(&result, "linesAdded"), count(&result, "linesRemoved"));
                        }
                    }
                    "file_write" => {
                        let Some(path) = text(&result, "path").or_else(|| text(input, "path")) else {
                            continue;
                        };
                        // An empty "before" is a new file. (An empty file that
                        // existed reads as created too; the counts are right
                        // either way.)
                        let created = count(&result, "oldContentChars") == Some(0)
                            || result.get("oldContent").and_then(Value::as_str) == Some("");
                        let kind = if created { ChangeKind::Created } else { ChangeKind::Modified };
                        add(&mut out, path, kind, count(&result, "linesAdded"), count(&result, "linesRemoved"));
                    }
                    "delete_path" => {
                        if let Some(path) = text(&result, "path").or_else(|| text(input, "path")) {
                            add(&mut out, path, ChangeKind::Deleted, None, None);
                        }
                    }
                    "move_path" => {
                        if result.get("moved").and_then(Value::as_bool) == Some(false) {
                            continue;
                        }
                        let from = text(&result, "oldPath").or_else(|| text(input, "old_path"));
                        let to = text(&result, "newPath").or_else(|| text(input, "new_path"));
                        if let Some(to) = to {
                            add(&mut out, to.clone(), ChangeKind::Moved, Some(0), Some(0));
                            if let Some(entry) = out.get_mut(&to) {
                                entry.from = from;
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    out.into_values().collect()
}

/// One line per path: "modified  src/a.rs  +3 −1  (2 edits)".
pub fn render(changes: &[FileChange]) -> String {
    if changes.is_empty() {
        return "Aurora's file tools changed nothing in this task.".to_string();
    }
    let mut lines: Vec<String> = changes
        .iter()
        .map(|change| {
            let kind = match change.kind {
                ChangeKind::Created => "created",
                ChangeKind::Modified => "modified",
                ChangeKind::Deleted => "deleted",
                ChangeKind::Moved => "moved",
            };
            let counts = match (change.added, change.removed, change.kind) {
                (_, _, ChangeKind::Deleted | ChangeKind::Moved) => String::new(),
                (Some(a), Some(r), _) => format!("  +{a} -{r}"),
                _ => "  (line counts not reported)".to_string(),
            };
            let from = change
                .from
                .as_deref()
                .map(|from| format!("  from {from}"))
                .unwrap_or_default();
            let edits = if change.edits > 1 { format!("  ({} edits)", change.edits) } else { String::new() };
            format!("{kind:<9} {}{counts}{from}{edits}", change.path)
        })
        .collect();
    lines.push(
        "\nOnly Aurora's own file tools are listed. Files a shell command changed (a formatter, \
         a generator, git) are not."
            .to_string(),
    );
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(id: &str, name: &str, input: Value) -> TaskEvent {
        TaskEvent::Tool { tool_use_id: id.into(), name: name.into(), input }
    }

    fn done(id: &str, name: &str, result: Value) -> TaskEvent {
        TaskEvent::ToolResult {
            tool_use_id: id.into(),
            name: name.into(),
            ok: true,
            content: result.to_string(),
            truncated_from: None,
        }
    }

    #[test]
    fn edits_to_one_file_are_summed() {
        let events = vec![
            call("1", "file_edit", json!({ "path": "src/a.rs" })),
            done("1", "file_edit", json!({ "success": true, "path": "src/a.rs", "linesAdded": 3, "linesRemoved": 1 })),
            call("2", "file_edit", json!({})),
            done("2", "file_edit", json!({ "success": true, "files": [
                { "path": "src/a.rs", "linesAdded": 2, "linesRemoved": 2 },
                { "path": "src/b.rs", "linesAdded": 1, "linesRemoved": 0 }
            ]})),
        ];
        let changes = collect(&events);
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].path, "src/a.rs");
        assert_eq!((changes[0].added, changes[0].removed, changes[0].edits), (Some(5), Some(3), 2));
    }

    #[test]
    fn a_new_file_a_deletion_and_a_move_are_told_apart() {
        let events = vec![
            call("1", "file_write", json!({ "path": "NEW.md" })),
            done("1", "file_write", json!({ "success": true, "path": "NEW.md", "linesAdded": 9, "linesRemoved": 0, "oldContentChars": 0 })),
            call("2", "delete_path", json!({ "path": "old.txt" })),
            done("2", "delete_path", json!({ "success": true, "path": "old.txt" })),
            call("3", "move_path", json!({ "old_path": "a.ts", "new_path": "b.ts" })),
            done("3", "move_path", json!({ "success": true, "moved": true, "oldPath": "a.ts", "newPath": "b.ts" })),
        ];
        let changes = collect(&events);
        let kind = |path: &str| changes.iter().find(|c| c.path == path).unwrap().kind;
        assert_eq!(kind("NEW.md"), ChangeKind::Created);
        assert_eq!(kind("old.txt"), ChangeKind::Deleted);
        assert_eq!(kind("b.ts"), ChangeKind::Moved);
        assert!(render(&changes).contains("from a.ts"));
    }

    #[test]
    fn a_several_file_edit_cut_short_still_lists_every_file() {
        // Task 20261107T231952-3a1089: four edited files missing from the list,
        // because each result reached the transcript cut at 16 KiB, mid-way
        // through the first file's old content, and no longer parsed.
        let input = json!({ "edits": [
            { "path": "app/MainActivity.kt", "old_string": "a", "new_string": "b" },
            { "path": "app/ui/JobFormatting.kt", "old_string": "c", "new_string": "d" }
        ]});
        let cut = r#"{"success":true,"multiFile":true,"filesEdited":2,"linesAdded":12,"linesRemoved":5,"files":[{"path":"app/MainActivity.kt","fullPath":"C:\\x","success":true,"totalReplacements":7,"linesAdded":10,"linesRemoved":4,"oldContent":"package com.alvan\n  if (!ok) openErrors = openErrors + (file.fil"#;
        let events = vec![
            call("1", "file_edit", input),
            TaskEvent::ToolResult {
                tool_use_id: "1".into(),
                name: "file_edit".into(),
                ok: true,
                content: cut.into(),
                truncated_from: Some(43_198),
            },
        ];
        let changes = collect(&events);
        assert_eq!(changes.len(), 2, "{changes:?}");
        let main = changes.iter().find(|c| c.path == "app/MainActivity.kt").unwrap();
        assert_eq!((main.kind, main.added, main.removed), (ChangeKind::Modified, Some(10), Some(4)));
        // The second file's entry was cut away: listed, counts unknown.
        let second = changes.iter().find(|c| c.path == "app/ui/JobFormatting.kt").unwrap();
        assert_eq!((second.added, second.removed), (None, None));
    }

    #[test]
    fn failed_calls_and_reads_change_nothing() {
        let events = vec![
            call("1", "file_edit", json!({ "path": "x" })),
            done("1", "file_edit", json!({ "success": false, "error": "no match" })),
            call("2", "file_read", json!({ "path": "y" })),
            done("2", "file_read", json!({ "content": "..." })),
        ];
        assert!(collect(&events).is_empty());
    }
}
