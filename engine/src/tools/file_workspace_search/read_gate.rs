//! Read before you change: the one rule `file_write` and `file_edit` share.
//!
//! An agent may not overwrite or edit a file that already has content until
//! this conversation has seen some of it. Any part counts — a `file_read` of
//! lines 1–30, a `grep` that returned one of its lines, a `code` search
//! passage. Every one of those tells the agent the file exists and how big it
//! is (`"Returned lines 1-14 of 1990"`), which is exactly what a blind writer
//! lacks.
//!
//! Why it exists: on 2026-10-25 an agent wanted to add a lesson to
//! `.knowledge/lesson.md`, assumed the file was new, and called `file_write`.
//! It replaced 2,005 lines with 12. The file was git-ignored, so nothing could
//! bring it back. The chat had never read the file — one read of any part
//! would have shown "of 1990" and sent it to `file_edit` instead.
//!
//! The 2026-08-11 version of this rule (gate every `file_edit` on a
//! `file_read`) was narrowed because it refused correct edits whose text came
//! from a `grep` hit. That gap is closed here instead of by dropping the rule:
//! search results that show a file's lines mark it as seen ([`record_shown`]).
//!
//! What stays allowed without a read: creating a file, and writing over an
//! empty one. Neither can lose anything.

use std::path::Path;

use serde_json::{json, Value};

use crate::agent_runtime::tool_executor::ToolContext;

use super::read_tracker;

/// Which tool is asking, so the refusal names the right next step.
#[derive(Clone, Copy)]
pub(crate) enum Change {
    Write,
    Edit,
}

/// The refusal for changing `resolved` when it holds content this chat has not
/// seen, or `None` when the change may go ahead.
///
/// Costs nothing when the file was seen. Otherwise it reads the file once off
/// the async runtime to count its lines, because the count is the fact the
/// agent was missing.
pub(crate) async fn refuse_unread(
    ctx: &ToolContext,
    change: Change,
    raw_path: &str,
    resolved: &str,
) -> Option<Value> {
    if read_tracker::was_seen(&ctx.thread_id, resolved) {
        return None;
    }
    // Not seen in THIS run. The chat may be older than the run (a restart, or
    // another Aurora continuing it): read its saved record once before
    // telling the agent it never read the file.
    let thread = ctx.thread_id.clone();
    let root = ctx.workspace_root.clone();
    let access = ctx.workspace_access;
    let _ = tokio::task::spawn_blocking(move || {
        read_tracker::restore_once(&thread, || seen_on_disk(&thread, root.as_deref(), access))
    })
    .await;
    if read_tracker::was_seen(&ctx.thread_id, resolved) {
        return None;
    }
    let path = resolved.to_string();
    let lines = tokio::task::spawn_blocking(move || existing_line_count(Path::new(&path)))
        .await
        .ok()
        .flatten()?;
    Some(refusal(change, raw_path, resolved, lines))
}

/// Resolved paths the saved conversation `thread` shows the agent read or
/// wrote. A chat with no saved record, or one that cannot be read, gives
/// nothing: the refusal then stands, as it would have before.
fn seen_on_disk(
    thread: &str,
    root: Option<&Path>,
    access: super::WorkspaceAccess,
) -> Vec<String> {
    let file = match crate::agent_runtime::project_dir::locate(thread) {
        Ok(Some(dir)) => dir.join(thread).join("conversation.jsonl"),
        Ok(None) => return Vec::new(),
        Err(error) => {
            crate::logging::log_warn("read_gate", &format!("locating chat {thread}: {error}"));
            return Vec::new();
        }
    };
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) => {
            crate::logging::log_warn("read_gate", &format!("reading {}: {error}", file.display()));
            return Vec::new();
        }
    };
    let seen: Vec<String> = super::read_history::seen_paths(&text)
        .into_iter()
        .filter_map(|raw| super::resolve_path_with_access(&raw, root, access).ok())
        .map(|resolved| resolved.to_string_lossy().into_owned())
        .collect();
    crate::logging::log_info(
        "read_gate",
        &format!("chat {thread}: {} file(s) it saw before this run restored from its record", seen.len()),
    );
    seen
}

/// Lines in an existing, non-empty file; `None` for a missing or empty one.
fn existing_line_count(path: &Path) -> Option<usize> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let newlines = bytes.iter().filter(|&&b| b == b'\n').count();
    Some(if bytes.ends_with(b"\n") { newlines } else { newlines + 1 })
}

fn refusal(change: Change, raw_path: &str, resolved: &str, lines: usize) -> Value {
    let size = if lines == 1 { "1 line".to_string() } else { format!("{lines} lines") };
    let (error, hint) = match change {
        Change::Write => (
            format!(
                "{raw_path} already exists ({size}) and this chat has not read any of it. \
                 Nothing was written: file_write would have replaced all {size}."
            ),
            "To add to the file, use file_edit. To replace it on purpose, read it first \
             (any part is enough) so you know what you are replacing, then write again."
                .to_string(),
        ),
        Change::Edit => (
            format!(
                "{raw_path} ({size}) has not been read in this chat. Nothing was changed."
            ),
            "Read the part you mean to change with file_read (a grep or code search that \
             returned its lines also counts), then send the edit with text copied from it."
                .to_string(),
        ),
    };
    json!({
        "success": false,
        "error": error,
        "path": raw_path,
        "fullPath": resolved,
        "lines": lines,
        "hint": hint,
        "needsRead": true,
    })
}

/// The refusal to overwrite a file that is no longer the one this chat read.
/// It replaced two lines the person had just added, and reported success
/// (native dogfood 2026-12-29, F5).
pub(crate) fn changed_since(raw_path: &str, resolved: &str) -> Value {
    json!({
        "success": false,
        "error": format!(
            "{raw_path} was changed by someone else after this chat last read it. Nothing was \
             written: file_write would have thrown those changes away."
        ),
        "path": raw_path,
        "fullPath": resolved,
        "hint": "Read the file again to see what changed. Then use file_edit, which keeps the \
                 other changes, or write again with them included.",
        "needsRead": true,
    })
}

/// Mark files whose lines a search result put in front of the agent as seen.
///
/// `paths` are as the search reported them — absolute, or relative to the
/// workspace. Each goes through the same resolver `file_edit` uses, so both
/// sides agree on the key however the path was spelled. A path that does not
/// resolve is skipped: it cannot be edited either.
pub(crate) fn record_shown<'a>(ctx: &ToolContext, paths: impl IntoIterator<Item = &'a str>) {
    let mut done = std::collections::HashSet::new();
    for raw in paths {
        if !done.insert(raw) {
            continue;
        }
        if let Ok(resolved) = super::resolve_path_with_access(
            raw,
            ctx.workspace_root.as_deref(),
            ctx.workspace_access,
        ) {
            read_tracker::record(&ctx.thread_id, &resolved.to_string_lossy());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_lines_with_and_without_a_final_newline() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.md");
        let b = tmp.path().join("b.md");
        let empty = tmp.path().join("empty.md");
        std::fs::write(&a, "one\ntwo\n").unwrap();
        std::fs::write(&b, "one\ntwo").unwrap();
        std::fs::write(&empty, "").unwrap();
        assert_eq!(existing_line_count(&a), Some(2));
        assert_eq!(existing_line_count(&b), Some(2));
        assert_eq!(existing_line_count(&empty), None);
        assert_eq!(existing_line_count(&tmp.path().join("missing.md")), None);
    }

    fn ctx_for(thread: &str, workspace: &Path) -> ToolContext {
        ToolContext {
            workspace_access: Default::default(),
            turn_id: "t".into(),
            tool_call_id: "c".into(),
            thread_id: thread.into(),
            workspace_root: Some(workspace.to_path_buf()),
            cancel_token: tokio_util::sync::CancellationToken::new(),
            spill_dir: None,
        }
    }

    /// The recorder chat (2026-12-11): read whole at 14:14, Aurora restarted,
    /// the edit at 05:35 refused as "has not been read in this chat". This
    /// run's memory is empty here exactly as it was after the restart.
    #[tokio::test]
    async fn a_file_read_before_a_restart_is_still_read() {
        let thread = "read-gate-restart-recorder";
        crate::agent_runtime::project_dir::test_thread(thread);
        let saved = crate::agent_runtime::project_dir::locate(thread).unwrap().unwrap()
            .join(thread).join("conversation.jsonl");
        let workspace = tempfile::tempdir().unwrap();
        let header = workspace.path().join("native/src/security/RecorderApi.h");
        std::fs::create_dir_all(header.parent().unwrap()).unwrap();
        std::fs::write(&header, "#pragma once\nstruct Recorder {};\n").unwrap();
        let other = workspace.path().join("never.h");
        std::fs::write(&other, "int x;\n").unwrap();
        let read = serde_json::json!({"role": "assistant", "blocks": [{"type": "tool_use", "id": "r1",
            "name": "file_read", "input": {"path": ["native/src/security/RecorderApi.h"]}}]});
        let result = serde_json::json!({"role": "tool", "blocks": [{"type": "tool_result", "tool_use_id": "r1",
            "content": serde_json::json!({"success": true, "files": [
                {"path": "native/src/security/RecorderApi.h", "success": true}]}).to_string()}]});
        std::fs::write(&saved, format!("{read}\n{result}\n")).unwrap();

        let ctx = ctx_for(thread, workspace.path());
        let resolved = super::super::resolve_path(&header.to_string_lossy(), Some(workspace.path())).unwrap();
        assert!(
            refuse_unread(&ctx, Change::Edit, "native/src/security/RecorderApi.h", &resolved.to_string_lossy())
                .await
                .is_none(),
            "read in this chat before the restart"
        );
        let resolved = super::super::resolve_path(&other.to_string_lossy(), Some(workspace.path())).unwrap();
        let refused = refuse_unread(&ctx, Change::Edit, "never.h", &resolved.to_string_lossy()).await;
        assert!(refused.is_some(), "a file the chat never read is still refused");
    }

    #[test]
    fn the_write_refusal_names_the_size_and_file_edit() {
        let v = refusal(Change::Write, ".knowledge/lesson.md", "/w/.knowledge/lesson.md", 1990);
        let error = v["error"].as_str().unwrap();
        assert!(error.contains("1990 lines"), "{error}");
        assert!(v["hint"].as_str().unwrap().contains("file_edit"));
        assert_eq!(v["success"], false);
        assert_eq!(v["needsRead"], true);
    }
}
