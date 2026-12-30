//! What a task delivered, whole: its final answer and the Canvas documents it
//! presented, written out as files the caller reads with its own tools.
//!
//! Field report 2026-12-14 (`DOCS/aurora-link-truncated-results.md`): an
//! agent that sent Aurora three audits got the final answers cut silently at
//! 16 KiB, and never got the Canvas report one of them was really about. It
//! summarised the cut text to its owner as if it had read everything. The
//! rules here:
//!
//! - A finished task's whole answer is written to `answer.md`, and every
//!   Canvas document it presented to a file of its own, in the task's
//!   [`Inbox::deliverables_dir`]. A caller on this PC reads them in whatever
//!   pieces it likes (Alvan's call, 2026-12-14: a file, not pages inside a
//!   tool reply).
//! - A tool reply carries the answer whole only when it is short
//!   ([`INLINE_CHARS`]). A longer one gets a [`PREVIEW_CHARS`] preview that
//!   says it is a preview, of how many characters, and names the file.
//! - Nothing is ever cut where nobody can see it.
//!
//! [`Inbox::deliverables_dir`]: super::super::inbox::Inbox::deliverables_dir

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::agent_runtime::artifacts;
use crate::agent_runtime::project_dir;
use crate::agent_runtime::session_store::SessionStore;

use super::super::task::{TaskEvent, MAX_EVENT_TEXT};

/// An answer up to this long is handed over whole in a tool reply.
///
/// About 6,000 tokens: well under the tool-result limits of the agents that
/// call these tools (Claude Code refuses an MCP result past 25,000 tokens).
pub const INLINE_CHARS: usize = 24_000;

/// The preview of a longer answer: enough to know what it is about.
pub const PREVIEW_CHARS: usize = 3_000;

/// The file the whole final answer is written to.
pub const ANSWER_FILE: &str = "answer.md";

/// A Canvas document a task presented.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CanvasDoc {
    pub id: String,
    pub title: String,
    /// `markdown`, `report`, `react`, `html`, `svg`, `mermaid` or `image`.
    pub kind: String,
    /// The newest version, `v1`, `v2`, ….
    pub version: String,
    /// Characters in that version.
    pub chars: usize,
    /// Where that version was written for the caller, once the task ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// The task's final answer, whole.
///
/// The `result` line has held the whole answer since 2026-12-14. Before
/// that it was cut at [`MAX_EVENT_TEXT`] bytes with nothing marking it; the
/// turn's own `text` lines were never cut, so for a cut answer they are joined
/// again here. The rebuilt text is used only when it starts with what the
/// `result` line holds, so a result line that says something else is never
/// replaced.
pub fn whole_result(events: &[TaskEvent], result: Option<String>) -> Option<String> {
    let result = result?;
    if result.len() + 4 < MAX_EVENT_TEXT {
        return Some(result);
    }
    let start = events
        .iter()
        .rposition(|event| matches!(event, TaskEvent::Dispatch { .. }))
        .map_or(0, |at| at + 1);
    let mut joined = String::new();
    for event in &events[start..] {
        if let TaskEvent::Text { text } = event {
            joined.push_str(text);
        }
    }
    let joined = joined.trim();
    if joined.len() > result.len() && joined.starts_with(result.as_str()) {
        Some(joined.to_string())
    } else {
        Some(result)
    }
}

/// Ids of the Canvas documents the task presented, first presented first.
/// Read from `present_artifact` results that succeeded.
pub fn presented(events: &[TaskEvent]) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for event in events {
        let TaskEvent::ToolResult { name, ok: true, content, .. } = event else { continue };
        if name != "present_artifact" {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(content) else { continue };
        let Some(id) = value.get("artifactId").and_then(Value::as_str) else { continue };
        if !ids.iter().any(|known| known == id) {
            ids.push(id.to_string());
        }
    }
    ids
}

/// The session store a project conversation lives in. `None` for a thread
/// that is not on disk under any project.
pub fn conversation_store(thread_id: &str) -> Option<SessionStore> {
    match project_dir::locate(thread_id) {
        Ok(Some(dir)) => Some(SessionStore::new_project(dir)),
        _ => None,
    }
}

fn kind_name(kind: artifacts::ArtifactKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_else(|| "document".to_string())
}

/// The documents named by `ids` with their newest text, as the conversation
/// holds them now. One that is no longer there (the person deleted it) is
/// left out.
pub fn canvas_docs(
    store: &SessionStore,
    thread_id: &str,
    ids: &[String],
) -> Result<Vec<(CanvasDoc, String)>, String> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let bundle = artifacts::load_bundle_unlocked(store, thread_id)?;
    Ok(ids
        .iter()
        .filter_map(|id| bundle.artifacts.iter().find(|record| &record.id == id))
        .filter_map(|record| {
            let latest = record.versions.last()?;
            Some((
                CanvasDoc {
                    id: record.id.clone(),
                    title: record.title.clone(),
                    kind: kind_name(record.kind),
                    version: latest.tag.clone(),
                    chars: latest.content.chars().count(),
                    file: None,
                },
                latest.content.clone(),
            ))
        })
        .collect())
}

/// The file extension a document of `kind` reads best as.
fn extension(kind: &str) -> &'static str {
    match kind {
        "react" => "tsx",
        "html" => "html",
        "svg" => "svg",
        "mermaid" => "mmd",
        "image" => "json",
        _ => "md",
    }
}

/// An artifact id as a file name: anything but letters, digits, `-`, `_`
/// and `.` becomes `-`.
fn file_stem(id: &str) -> String {
    id.chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' })
        .collect()
}

/// Write `text` to `path` unless the file already holds exactly it. Through a
/// temp file, so a reader never sees half of it.
fn write_if_changed(path: &Path, text: &str) -> io::Result<()> {
    if fs::read(path).is_ok_and(|held| held == text.as_bytes()) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("partial");
    fs::write(&temp, text)?;
    fs::rename(&temp, path)
}

/// Write the whole answer into `dir`. Returns its path.
pub fn write_answer(dir: &Path, answer: &str) -> io::Result<PathBuf> {
    let path = dir.join(ANSWER_FILE);
    write_if_changed(&path, answer)?;
    Ok(path)
}

/// Write one Canvas document into `dir`. Returns its path.
pub fn write_canvas(dir: &Path, doc: &CanvasDoc, content: &str) -> io::Result<PathBuf> {
    let path = dir.join(format!("canvas-{}.{}", file_stem(&doc.id), extension(&doc.kind)));
    write_if_changed(&path, content)?;
    Ok(path)
}

/// A text under `heading`, as a tool reply carries it: whole when short,
/// otherwise a preview that says so and names `file`, which holds all of it.
pub fn present_answer(heading: &str, text: &str, file: Option<&str>) -> String {
    let total = text.chars().count();
    if total <= INLINE_CHARS {
        return match file {
            Some(path) if total > PREVIEW_CHARS => format!("{heading} (whole; also in {path}):\n{text}"),
            _ => format!("{heading}:\n{text}"),
        };
    }
    let preview: String = text.chars().take(PREVIEW_CHARS).collect();
    let where_ = match file {
        Some(path) => format!("The whole text is in {path}: read that file before relying on any of it."),
        None => "No file holds the rest; see the warning above.".to_string(),
    };
    format!(
        "{heading} (PREVIEW ONLY: the first {PREVIEW_CHARS} of {total} characters):\n{preview}\n\
         [Preview ends here; {} more characters are not shown. {where_}]",
        total - PREVIEW_CHARS
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_runtime::artifacts::{ArtifactKind, ArtifactRecord, ArtifactVersion, ThreadArtifactBundle};
    use crate::cli_delegate::task::ResultKind;
    use serde_json::json;

    fn dispatch() -> TaskEvent {
        TaskEvent::Dispatch {
            task_id: "t".into(),
            thread_id: "th".into(),
            workspace_path: "E:\\p".into(),
            model: None,
            at: "now".into(),
        }
    }

    #[test]
    fn an_answer_cut_by_an_older_aurora_is_rebuilt_from_its_text_lines() {
        // The 2026-12-13 transcripts: 68,225 characters written, the result
        // line holding the first 16,384 bytes.
        let answer = "| Desk | backend |\n".repeat(4_000);
        let mut cut = MAX_EVENT_TEXT;
        while !answer.is_char_boundary(cut) {
            cut -= 1;
        }
        let mut events = vec![TaskEvent::Text { text: "an earlier turn".into() }, dispatch()];
        events.extend(answer.as_bytes().chunks(500).map(|piece| TaskEvent::Text {
            text: String::from_utf8(piece.to_vec()).unwrap(),
        }));
        events.push(TaskEvent::Result {
            subtype: ResultKind::Success,
            result: Some(answer[..cut].to_string()),
            error: None,
            duration_ms: 1,
            num_turns: 1,
        });
        let rebuilt = whole_result(&events, Some(answer[..cut].to_string())).unwrap();
        assert_eq!(rebuilt, answer.trim());
    }

    #[test]
    fn a_short_or_different_result_is_kept_as_it_is() {
        let events = vec![dispatch(), TaskEvent::Text { text: "Done, all green. And more".into() }];
        assert_eq!(whole_result(&events, Some("Done.".into())).as_deref(), Some("Done."));
        assert_eq!(whole_result(&events, None), None);
        let long = "x".repeat(MAX_EVENT_TEXT);
        let other = vec![dispatch(), TaskEvent::Text { text: "y".repeat(MAX_EVENT_TEXT * 2) }];
        assert_eq!(whole_result(&other, Some(long.clone())), Some(long));
    }

    #[test]
    fn a_long_answer_is_a_labelled_preview_that_names_its_file() {
        let text = "é".repeat(INLINE_CHARS + 10);
        let shown = present_answer("What it said at the end", &text, Some("C:\\t.files\\answer.md"));
        assert!(shown.starts_with(&format!(
            "What it said at the end (PREVIEW ONLY: the first {PREVIEW_CHARS} of {} characters):",
            INLINE_CHARS + 10
        )));
        assert!(shown.contains(&format!("{} more characters are not shown", INLINE_CHARS + 10 - PREVIEW_CHARS)));
        assert!(shown.contains("C:\\t.files\\answer.md"));
        assert!(shown.chars().count() < PREVIEW_CHARS + 400);

        // Short: whole, nothing added.
        assert_eq!(present_answer("H", "short", Some("x")), "H:\nshort");
    }

    #[test]
    fn the_answer_file_holds_every_character_and_is_rewritten_only_when_it_changed() {
        let dir = tempfile::tempdir().unwrap();
        let answer = "| De".repeat(20_000) + "cision ü";
        let path = write_answer(dir.path(), &answer).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), answer);
        let first = fs::metadata(&path).unwrap().modified().unwrap();
        write_answer(dir.path(), &answer).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), first);
        write_answer(dir.path(), "changed").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "changed");
    }

    #[test]
    fn a_presented_canvas_is_listed_and_written_out() {
        let root = tempfile::tempdir().unwrap();
        let store = SessionStore::new_project(root.path().to_owned());
        store.ensure_thread("th", None, None).unwrap();
        let report = "# Staff permissions audit\n".repeat(800);
        let bundle = ThreadArtifactBundle {
            thread_id: "th".into(),
            selected_artifact_id: None,
            selected_version_tag: None,
            artifacts: vec![ArtifactRecord {
                id: "gp-staff-permissions".into(),
                title: "Staff permissions audit".into(),
                kind: ArtifactKind::Markdown,
                versions: vec![ArtifactVersion { tag: "v1".into(), content: report.clone(), created_at: "now".into() }],
            }],
        };
        fs::write(store.artifacts_path("th"), serde_json::to_vec(&bundle).unwrap()).unwrap();

        let events = vec![
            TaskEvent::ToolResult {
                tool_use_id: "a".into(),
                name: "present_artifact".into(),
                ok: true,
                content: json!({ "success": true, "artifactId": "gp-staff-permissions", "versionTag": "v1" }).to_string(),
                truncated_from: None,
            },
            TaskEvent::ToolResult {
                tool_use_id: "b".into(),
                name: "present_artifact".into(),
                ok: false,
                content: json!({ "artifactId": "broken" }).to_string(),
                truncated_from: None,
            },
        ];
        let ids = presented(&events);
        assert_eq!(ids, vec!["gp-staff-permissions".to_string()]);
        let docs = canvas_docs(&store, "th", &ids).unwrap();
        assert_eq!(docs.len(), 1);
        let (doc, content) = &docs[0];
        assert_eq!(doc.kind, "markdown");
        assert_eq!(doc.chars, report.chars().count());

        let out = tempfile::tempdir().unwrap();
        let path = write_canvas(out.path(), doc, content).unwrap();
        assert!(path.ends_with("canvas-gp-staff-permissions.md"));
        assert_eq!(fs::read_to_string(path).unwrap(), report);
        assert_eq!(file_stem("a/b c"), "a-b-c");
    }
}
