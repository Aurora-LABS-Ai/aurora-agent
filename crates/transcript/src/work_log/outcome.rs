//! What a step came to, on its own row: lines written and taken away, lines
//! read, matches, files, results. The names of the counts are the engine's, as
//! saved in real chats: a read says `totalLines` for one file (all of it) and
//! `lines` for each of several, and only `lines` was looked for until
//! 2026-12-28.

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::Value;

use super::header::{arguments, detail};
use super::model::Call;
use super::results::{json, line_counts};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Lines added and removed.
    Lines(u64, u64),
    Words(String),
}

/// What stands behind a row's title.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Said {
    pub detail: String,
    /// The files of an edit of several, each path once, in the order they were
    /// named; empty for one file. The row says their names ("2 files" told
    /// nobody which, Alvan, 2026-12-30).
    pub files: Vec<String>,
    pub outcome: Option<Outcome>,
}

fn count(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", grouped(n), if n == 1 { one } else { many })
}

/// `12400` as `12,400`.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn number(value: &Value, key: &str) -> Option<u64> {
    value.get(key)?.as_u64()
}

fn writes(tool: &str) -> bool {
    matches!(tool, "file_write" | "file_create")
}

fn edits(tool: &str) -> bool {
    writes(tool) || matches!(tool, "file_edit" | "file_patch" | "search_replace" | "multi_search_replace")
}

/// The lines of a file that is still being written: its `content` as far as it
/// has come.
fn written_so_far(args: &str) -> Option<u64> {
    let from = args.find("\"content\"")? + "\"content\"".len();
    let text = args[from..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let mut lines = 0;
    // Something stands after the last line's end.
    let mut open = false;
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '"' => break,
            '\\' => match letters.next() {
                Some('n') => {
                    lines += 1;
                    open = false;
                }
                Some(_) => open = true,
                None => break,
            },
            _ => open = true,
        }
    }
    let lines = lines + u64::from(open);
    (lines > 0).then_some(lines)
}

fn outcome(call: &Call) -> Option<Outcome> {
    if call.failed {
        return None;
    }
    let result = json(call.result.as_deref());
    if edits(&call.tool) {
        let (added, removed) = match &result {
            Some(result) => match (number(result, "linesAdded"), number(result, "linesRemoved")) {
                (None, None) => {
                    let (added, removed) = line_counts(call);
                    (added as u64, removed as u64)
                }
                (added, removed) => (added.unwrap_or(0), removed.unwrap_or(0)),
            },
            // An edit's own lines are only known once it is whole.
            None if call.running && writes(&call.tool) => (written_so_far(&call.args)?, 0),
            None => return None,
        };
        return (added + removed > 0).then_some(Outcome::Lines(added, removed));
    }
    let result = result?;
    let words = match call.tool.as_str() {
        "grep" => {
            let matches = number(&result, "totalMatches")
                .or_else(|| result.get("matches")?.as_array().map(|all| all.len() as u64))?;
            match number(&result, "totalFiles") {
                _ if matches == 0 => "No matches".to_string(),
                Some(files) => format!(
                    "{} \u{00b7} {}",
                    count(matches, "match", "matches"),
                    count(files, "file", "files")
                ),
                None => count(matches, "match", "matches"),
            }
        }
        "glob" => match number(&result, "count")
            .or_else(|| result.get("files")?.as_array().map(|all| all.len() as u64))?
        {
            0 => "No matches".to_string(),
            files => count(files, "file", "files"),
        },
        "auroro_websearch" => {
            let found = result.get("search")?.get("results")?.as_array()?.len() as u64;
            count(found, "result", "results")
        }
        _ => return None,
    };
    Some(Outcome::Words(words))
}

/// The files an edit changed, by its answer; until that comes, the ones its
/// arguments have named so far.
fn edited_files(call: &Call) -> Vec<String> {
    if !edits(&call.tool) {
        return Vec::new();
    }
    let answered = json(call.result.as_deref()).and_then(|result| {
        let files = result.get("files")?.as_array()?.iter();
        Some(files.filter_map(|file| Some(file.get("path")?.as_str()?.to_string())).collect::<Vec<_>>())
    });
    let mut seen = std::collections::HashSet::new();
    answered
        .filter(|files| !files.is_empty())
        .unwrap_or_else(|| arguments(&call.args, "path"))
        .into_iter()
        .filter(|path| seen.insert(path.replace('\\', "/").to_lowercase()))
        .collect()
}

fn read(call: &Call) -> Said {
    let files = Some(edited_files(call)).filter(|files| files.len() > 1).unwrap_or_default();
    Said {
        detail: if files.is_empty() { detail(call) } else { String::new() },
        files,
        outcome: outcome(call),
    }
}

/// By the call, and by how far its arguments and its answer have come.
type Seen = HashMap<(String, usize, usize, bool), Said>;

/// More rows than any view draws at once.
const KEPT: usize = 512;

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::default();
}

/// Worked out once per call: a row is drawn every frame, and an answer can be
/// a whole file.
pub(crate) fn said(call: &Call) -> Said {
    let key = (
        call.id.clone(),
        call.args.len(),
        call.result.as_ref().map_or(0, |result| result.len()),
        call.running,
    );
    if let Some(said) = SEEN.with(|seen| seen.borrow().get(&key).cloned()) {
        return said;
    }
    let said = read(call);
    SEEN.with(|seen| {
        let mut seen = seen.borrow_mut();
        if seen.len() >= KEPT {
            seen.clear();
        }
        seen.insert(key, said.clone());
    });
    said
}

#[cfg(test)]
mod tests {
    use super::{read, written_so_far, Outcome};
    use crate::work_log::model::Call;

    fn call(tool: &str, args: &str, result: &str) -> Call {
        Call {
            tool: tool.into(),
            args: args.into(),
            result: (!result.is_empty()).then(|| result.into()),
            running: result.is_empty(),
            ..Call::default()
        }
    }

    fn said(tool: &str, args: &str, result: &str) -> (String, Option<Outcome>) {
        let said = read(&call(tool, args, result));
        (said.detail, said.outcome)
    }

    /// The shapes are the engine's own, as saved in real chats.
    #[test]
    fn a_change_says_its_lines() {
        let write = r#"{"path":"src/StudioKeys.h","content":"a\nb\n"}"#;
        assert_eq!(
            said("file_write", write, r#"{"path":"src/StudioKeys.h","linesAdded":42,"linesRemoved":0,"success":true}"#),
            ("StudioKeys.h".into(), Some(Outcome::Lines(42, 0)))
        );
        let several = r#"{"files":[{"path":"a.h","linesAdded":3},{"path":"b.h","linesAdded":4}],"linesAdded":7,"linesRemoved":2,"success":true}"#;
        let both = read(&call("file_edit", r#"{"edits":[{"path":"a.h"}]}"#, several));
        assert_eq!((both.files, both.outcome), (vec!["a.h".into(), "b.h".into()], Some(Outcome::Lines(7, 2))));
        assert_eq!(both.detail, "", "the names say it");
        // An older answer without the counts is counted from what it changed.
        let old = r#"{"path":"a.h","oldContent":"x\n","newContent":"x\ny\n"}"#;
        assert_eq!(said("file_edit", "{}", old).1, Some(Outcome::Lines(1, 0)));
        let mut failed = call("file_edit", write, r#"{"success":false,"error":"no"}"#);
        failed.failed = true;
        assert_eq!(read(&failed).outcome, None);
    }

    /// While the arguments arrive, and never a path out of the code being written.
    #[test]
    fn an_edit_names_its_files_as_they_come() {
        let files = |args: &str| read(&call("file_edit", args, "")).files;
        let first = r#"{"affected_paths":["src/a.h"],"edits":[{"path":"src/a.h","old_string":"{\"path\":\"x.h\"}","new_string":"y"}"#;
        assert!(files(first).is_empty(), "one file is named as before");
        assert_eq!(read(&call("file_edit", first, "")).detail, "a.h");
        let second = format!(r#"{first},{{"path":"src\\A.h","old_string":"1"}},{{"path":"src/b.h","old_str"#);
        assert_eq!(files(&second), ["src/a.h", "src/b.h"], "each once");
        assert!(read(&call("file_read", &second, "")).files.is_empty());
    }

    #[test]
    fn a_file_being_written_counts_up() {
        assert_eq!(said("file_write", r#"{"path":"a.h","content":"one\ntwo\nthr"#, "").1, Some(Outcome::Lines(3, 0)));
        assert_eq!(written_so_far(r#"{"content":"say \"hi\"\n"#), Some(1));
        assert_eq!(written_so_far(r#"{"content":"one\n","path":"b\n"}"#), Some(1));
        assert_eq!(written_so_far(r#"{"path":"a.h","content":""#), None);
        assert_eq!(said("file_edit", r#"{"path":"a.h","new_string":"one\ntwo"#, "").1, None);
    }

    #[test]
    fn a_search_says_what_it_found() {
        let words = |tool, result| match said(tool, "{}", result).1 {
            Some(Outcome::Words(words)) => words,
            other => panic!("{other:?}"),
        };
        assert_eq!(words("grep", r#"{"totalMatches":1031,"totalFiles":4,"matches":[]}"#), "1,031 matches \u{00b7} 4 files");
        assert_eq!(words("grep", r#"{"totalMatches":0,"totalFiles":0,"matches":[]}"#), "No matches");
        assert_eq!(words("glob", r#"{"count":1,"files":["a"]}"#), "1 file");
        assert_eq!(words("auroro_websearch", r#"{"search":{"results":[{},{}]}}"#), "2 results");
        assert_eq!(said("auroro_websearch", "{}", r#"{"document":{"title":"x"}}"#).1, None);
        assert_eq!(said("shell_execute", "{}", r#"{"exitCode":0}"#).1, None);
    }
}
