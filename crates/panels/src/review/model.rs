//! What a chat changed: the saved tool results, folded per file the way
//! `collectFileChanges` does it (first "before" to last "after").

use std::collections::HashMap;
use std::sync::Arc;

use aurora_transcript::diff::{lines_of, FileDiff, Kind};
use serde_json::Value;

pub(super) const TOOLS: [&str; 6] = [
    "file_write",
    "file_edit",
    "file_create",
    "file_patch",
    "search_replace",
    "multi_search_replace",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Last,
}

/// One file's net change.
#[derive(Debug)]
pub struct Change {
    /// As the agent wrote it.
    pub path: String,
    /// Absolute, when the result said so.
    pub full_path: Option<String>,
    /// The changed lines, not yet coloured: colouring reads both whole files,
    /// so it waits until the file is drawn.
    pub diff: FileDiff,
    /// The whole file before and after.
    pub source: Arc<(String, String)>,
    pub edits: u32,
    /// The saved history kept only the first part of the file.
    pub cut: bool,
    /// The first changed line of the file as it is now, from 1.
    pub line: usize,
}

struct Side {
    old: String,
    new: String,
    full_path: Option<String>,
    edits: u32,
    cut: bool,
}

/// Cuts off the marker the engine leaves where it shortened a saved field.
fn whole(text: &str) -> (&str, bool) {
    let trimmed = text.trim_end();
    if trimmed.ends_with("bytes in persisted history]") {
        if let Some(at) = trimmed.rfind("[truncated ") {
            return (trimmed[..at].trim_end_matches('\n'), true);
        }
    }
    (text, false)
}

/// The runs of assistant messages, one per thing that started them.
fn runs(thread: &Value) -> Vec<Vec<&Value>> {
    let mut runs: Vec<Vec<&Value>> = vec![Vec::new()];
    for message in thread["messages"].as_array().into_iter().flatten() {
        match message["role"].as_str() {
            Some("user" | "process" | "compaction" | "agent_report") => runs.push(Vec::new()),
            Some("assistant") => runs.last_mut().expect("never empty").push(message),
            _ => {}
        }
    }
    runs.retain(|run| !run.is_empty());
    runs
}

/// The files of one result that carries both sides: `(entry, before, after)`.
fn entries(result: &Value) -> Vec<(&Value, &str, &str)> {
    let both = |entry: &'_ Value| -> Option<()> {
        entry["oldContent"].as_str()?;
        entry["newContent"].as_str().map(drop)
    };
    let listed: Vec<&Value> = result["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| both(e).is_some())
        .collect();
    let all = if listed.is_empty() && both(result).is_some() {
        vec![result]
    } else {
        listed
    };
    all.into_iter()
        .filter_map(|e| Some((e, e["oldContent"].as_str()?, e["newContent"].as_str()?)))
        .collect()
}

fn first_changed(diff: &FileDiff) -> usize {
    let Some(at) = diff
        .rows
        .iter()
        .position(|r| matches!(r.kind, Kind::Added | Kind::Removed))
    else {
        return 1;
    };
    // A removal has no line of its own now: the next one that does.
    diff.rows[at..]
        .iter()
        .find_map(|r| r.new)
        .or_else(|| diff.rows[..at].iter().rev().find_map(|r| r.new))
        .unwrap_or(1)
}

/// How many turns changed files or called tools.
pub fn turns(thread: &Value) -> usize {
    runs(thread).len()
}

/// Every changed file in the order it was first touched.
pub fn collect(thread: &Value, scope: Scope) -> Vec<Change> {
    let mut runs = runs(thread);
    if scope == Scope::Last {
        runs = runs.pop().into_iter().collect();
    }
    let mut order: Vec<String> = Vec::new();
    let mut files: HashMap<String, Side> = HashMap::new();
    for call in runs
        .into_iter()
        .flatten()
        .flat_map(|m| m["tool_calls"].as_array().into_iter().flatten())
    {
        if !call["name"].as_str().is_some_and(|n| TOOLS.contains(&n)) {
            continue;
        }
        let read = |key: &str| -> Value {
            call[key]
                .as_str()
                .and_then(|text| serde_json::from_str(text).ok())
                .unwrap_or(Value::Null)
        };
        let (args, result) = (read("arguments"), read("result"));
        for (entry, old, new) in entries(&result) {
            let path = entry["path"]
                .as_str()
                .or_else(|| args["path"].as_str())
                .or_else(|| args["file_path"].as_str())
                .unwrap_or_default();
            if path.is_empty() {
                continue;
            }
            let ((old, cut_old), (new, cut_new)) = (whole(old), whole(new));
            let full_path = entry["fullPath"].as_str().map(str::to_string);
            match files.get_mut(path) {
                Some(side) => {
                    side.new = new.to_string();
                    side.edits += 1;
                    side.cut |= cut_old || cut_new;
                    side.full_path = full_path.or_else(|| side.full_path.take());
                }
                None => {
                    order.push(path.to_string());
                    files.insert(
                        path.to_string(),
                        Side {
                            old: old.to_string(),
                            new: new.to_string(),
                            full_path,
                            edits: 1,
                            cut: cut_old || cut_new,
                        },
                    );
                }
            }
        }
    }
    order
        .into_iter()
        .filter_map(|path| {
            let side = files.remove(&path)?;
            let (rows, added, removed) = lines_of(&side.old, &side.new);
            let diff = FileDiff {
                path: path.clone(),
                rows,
                added,
                removed,
                colors: Vec::new(),
            };
            Some(Change {
                line: first_changed(&diff),
                path,
                full_path: side.full_path,
                diff,
                source: Arc::new((side.old, side.new)),
                edits: side.edits,
                cut: side.cut,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(name: &str, args: Value, result: Value) -> Value {
        json!({"id": "c", "name": name, "arguments": args.to_string(), "result": result.to_string()})
    }

    fn thread() -> Value {
        json!({"messages": [
            {"role": "user", "content": "one"},
            {"role": "assistant", "tool_calls": [
                call("file_edit", json!({"path": "a.rs"}), json!({"oldContent": "1\n2\n3\n", "newContent": "1\nx\n3\n"})),
                call("file_read", json!({"path": "b.rs"}), json!({"content": "no"})),
                json!({"id": "bad", "name": "file_edit", "arguments": "{", "result": "not json"}),
            ]},
            {"role": "user", "content": "two"},
            {"role": "assistant", "tool_calls": [
                call("file_edit", json!({}), json!({"files": [
                    {"path": "a.rs", "fullPath": "C:/p/a.rs", "oldContent": "1\nx\n3\n", "newContent": "1\ny\n3\n"},
                    {"path": "c.rs", "oldContent": "", "newContent": "new\n[truncated 90 bytes in persisted history]"},
                ]})),
            ]},
        ]})
    }

    #[test]
    fn a_file_changed_twice_shows_first_before_to_last_after() {
        let all = collect(&thread(), Scope::All);
        assert_eq!(all.len(), 2);
        assert_eq!(
            (all[0].path.as_str(), all[0].edits, all[0].line),
            ("a.rs", 2, 2)
        );
        assert_eq!((all[0].diff.added, all[0].diff.removed), (1, 1));
        assert!(all[0].diff.rows.iter().any(|r| r.text == "2"));
        assert_eq!(all[0].full_path.as_deref(), Some("C:/p/a.rs"));
        assert!(all[1].cut);
        assert_eq!(all[1].diff.added, 1);
    }

    /// `cargo test --lib -- --ignored --nocapture how_long` prints the time
    /// the first read spends working out the diffs.
    #[test]
    #[ignore]
    fn how_long_many_files_take() {
        for files in [60, 600] {
            let calls: Vec<Value> = (0..files)
                .map(|n| {
                    let old: String = (0..200).map(|i| format!("let value_{i} = {n};\n")).collect();
                    let new = old.replace("value_7 ", "renamed_7 ");
                    call(
                        "file_edit",
                        json!({"path": format!("src/deep/folder/file_{n}.rs")}),
                        json!({"oldContent": old, "newContent": new}),
                    )
                })
                .collect();
            let thread = json!({"messages": [{"role": "user"}, {"role": "assistant", "tool_calls": calls}]});
            let start = std::time::Instant::now();
            assert_eq!(collect(&thread, Scope::All).len(), files);
            println!("{files} files: {:?} for one scope", start.elapsed());
        }
    }

    #[test]
    fn last_turn_is_only_the_newest_run() {
        let last = collect(&thread(), Scope::Last);
        assert_eq!(last[0].edits, 1);
        assert!(last[0].diff.rows.iter().any(|r| r.text == "x"));
        let talk = json!({"messages": [
            {"role": "assistant", "tool_calls": [call("file_write", json!({"path": "a"}), json!({"oldContent": "", "newContent": "a"}))]},
            {"role": "user"}, {"role": "assistant", "content": "just words"},
        ]});
        assert!(collect(&talk, Scope::Last).is_empty());
        assert_eq!(collect(&talk, Scope::All).len(), 1);
    }
}
