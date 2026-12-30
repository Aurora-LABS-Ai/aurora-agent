//! What a finished reply did, in one line (`turn-summary.ts`): files changed
//! with their line counts, commands run and the tokens the model wrote. Only
//! calls that succeeded count. Pure.

use std::collections::HashSet;

use serde_json::Value;

use super::header::argument;
use super::model::{Call, Row};
use super::results;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Summary {
    pub files: usize,
    pub added: usize,
    pub removed: usize,
    pub commands: usize,
    pub output_tokens: u64,
    pub estimated: bool,
}

fn edits_files(tool: &str) -> bool {
    matches!(
        tool,
        "file_write" | "file_create" | "file_edit" | "file_patch" | "search_replace" | "multi_search_replace"
    )
}

/// One spelling per file: slashes unified, a leading `./` dropped, case folded.
fn one_name(path: &str) -> String {
    let path = path.trim().replace('\\', "/").to_lowercase();
    path.strip_prefix("./").unwrap_or(&path).to_string()
}

/// Every file a modify call names: its `path`, and each batch edit's own.
fn paths(call: &Call) -> Vec<String> {
    let top = argument(&call.args, "path").or_else(|| argument(&call.args, "file_path"));
    let args: Value = serde_json::from_str(&call.args).unwrap_or(Value::Null);
    let mut out: Vec<String> = args["edits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|edit| edit["path"].as_str().map(str::to_string).or_else(|| top.clone()))
        .collect();
    if out.is_empty() {
        out.extend(top);
    }
    out
}

/// The tally of a turn's rows, or `None` when it made no call at all: a reply
/// that only talked has nothing to sum up. `tokens` are of its requests.
pub(crate) fn summarize<'a>(
    rows: impl IntoIterator<Item = &'a Row>,
    tokens: u64,
    estimated: bool,
) -> Option<Summary> {
    let mut out = Summary {
        output_tokens: tokens,
        estimated,
        ..Summary::default()
    };
    let mut files = HashSet::new();
    let mut called = false;
    for row in rows {
        let calls: &[Call] = match row {
            Row::Tools { calls, .. } => calls,
            Row::Canvas { call, .. } => std::slice::from_ref(call),
            _ => continue,
        };
        for call in calls {
            called = true;
            if call.running || call.failed {
                continue;
            }
            if matches!(call.tool.as_str(), "shell_execute" | "shell_spawn") {
                out.commands += 1;
            } else if edits_files(&call.tool) {
                files.extend(paths(call).iter().map(|path| one_name(path)));
                let (added, removed) = results::line_counts(call);
                out.added += added;
                out.removed += removed;
            }
        }
    }
    out.files = files.len();
    called.then_some(out)
}

/// `1,503` / `12.4k` / `1.2M`: compact once it stops being readable whole.
pub(crate) fn token_count(n: u64) -> String {
    if n < 10_000 {
        let digits = n.to_string();
        return match digits.len() {
            0..=3 => digits,
            len => format!("{},{}", &digits[..len - 3], &digits[len - 3..]),
        };
    }
    if n < 1_000_000 {
        let places = usize::from(n < 100_000);
        return format!("{:.places$}k", n as f64 / 1000.0);
    }
    format!("{:.1}M", n as f64 / 1_000_000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(tool: &str, args: &str, failed: bool) -> Call {
        Call {
            tool: tool.into(),
            args: args.into(),
            failed,
            ..Call::default()
        }
    }

    #[test]
    fn only_what_succeeded_is_counted_and_one_file_once() {
        let rows = [Row::Tools {
            id: "t".into(),
            calls: vec![
                call("file_write", r#"{"path":"a.rs","content":"one\ntwo\n"}"#, false),
                call("file_edit", r#"{"path":".\\A.rs","old_string":"one","new_string":"1"}"#, false),
                call("file_edit", r#"{"path":"b.rs","old_string":"x","new_string":"y"}"#, true),
                call("shell_execute", "{}", false),
                call("shell_execute", "{}", true),
                call("file_read", "{}", false),
            ],
        }];
        let summary = summarize(&rows, 1503, false).unwrap();
        assert_eq!(
            (summary.files, summary.added, summary.removed, summary.commands),
            (1, 3, 1, 1)
        );
        assert_eq!(summarize(&[], 10, false), None);
    }

    #[test]
    fn tokens_read_as_today() {
        for (n, words) in [(0, "0"), (999, "999"), (1503, "1,503"), (12_400, "12.4k"), (150_000, "150k"), (1_200_000, "1.2M")] {
            assert_eq!(token_count(n), words);
        }
    }
}
