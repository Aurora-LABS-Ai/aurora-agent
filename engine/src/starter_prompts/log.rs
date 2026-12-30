//! Every starter run, whole, in the project's `starter-prompts.jsonl`.
//!
//! Alvan's ask (2026-11-14): keep every model answer and tool call, per
//! project, so the rows can be judged later from evidence, the same way
//! `suggestions.jsonl` is for quick replies. One line per run (`kind: "run"`)
//! with the exact brief sent, the raw answer, the tool calls, the rows kept,
//! usage, timing and any error; one line per thing the person did with the
//! rows (`kind: "outcome"`).

use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::brief::ProjectFacts;
use super::StarterRow;

pub const LOG_FILE: &str = "starter-prompts.jsonl";

#[derive(Debug, Clone, Serialize)]
pub struct BriefStats {
    /// `tree-only` (no chats yet) or `full`.
    pub shape: &'static str,
    pub chats: usize,
    pub tree_entries: usize,
    pub tree_cut: bool,
    pub uncommitted_files: Option<usize>,
    pub notes: Vec<String>,
    pub failed_runs: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunRecord {
    pub kind: &'static str,
    pub run_id: String,
    pub at: String,
    pub model: String,
    pub prompt_version: &'static str,
    pub brief: BriefStats,
    pub input_chars: usize,
    /// The exact text the model read.
    pub input: String,
    pub thinking: String,
    pub raw_text: String,
    /// Every tool call in the answer, the asked-for one or not.
    pub tool_calls: Vec<Value>,
    /// `tool`, `text` or `none`.
    pub answered_via: &'static str,
    pub rows: Vec<StarterRow>,
    pub usage: Option<Value>,
    pub stop_reason: Option<String>,
    pub latency_ms: u64,
    pub error: Option<String>,
}

impl RunRecord {
    pub fn new(run_id: &str, model: &str, facts: &ProjectFacts, input: &str) -> Self {
        Self {
            kind: "run",
            run_id: run_id.to_string(),
            at: chrono::Utc::now().to_rfc3339(),
            model: model.to_string(),
            prompt_version: super::PROMPT_VERSION,
            brief: BriefStats {
                shape: facts.shape(),
                chats: facts.chats.len(),
                tree_entries: facts.tree.len(),
                tree_cut: facts.tree_cut,
                uncommitted_files: facts.git.as_ref().map(|g| g.total),
                notes: facts.notes.iter().map(|(name, _)| name.clone()).collect(),
                failed_runs: facts.failed_runs.len(),
            },
            input_chars: input.chars().count(),
            input: input.to_string(),
            thinking: String::new(),
            raw_text: String::new(),
            tool_calls: Vec::new(),
            answered_via: "none",
            rows: Vec::new(),
            usage: None,
            stop_reason: None,
            latency_ms: 0,
            error: None,
        }
    }
}

/// What the person did with a set of rows.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeInput {
    pub run_id: Option<String>,
    /// `clicked` (filled the box), `opened-chat` (a continue row), `refreshed`.
    pub action: String,
    pub row_index: Option<usize>,
    pub title: Option<String>,
}

#[derive(Serialize)]
struct OutcomeRecord<'a> {
    kind: &'static str,
    at: String,
    #[serde(flatten)]
    outcome: &'a OutcomeInput,
}

/// Append one run. A failure to write is logged and never fails the run: the
/// rows are still shown.
pub fn write_run(project_dir: &Path, record: &RunRecord) {
    append(project_dir, record);
}

pub fn write_outcome(project_dir: &Path, outcome: &OutcomeInput) -> Result<(), String> {
    let record = OutcomeRecord { kind: "outcome", at: chrono::Utc::now().to_rfc3339(), outcome };
    let line = serde_json::to_string(&record).map_err(|e| e.to_string())?;
    append_line(project_dir, &line)
}

fn append<T: Serialize>(project_dir: &Path, record: &T) {
    let result = serde_json::to_string(record)
        .map_err(|e| e.to_string())
        .and_then(|line| append_line(project_dir, &line));
    if let Err(error) = result {
        crate::logging::log_warn(
            "starter_prompts",
            &format!("could not write {} in {}: {error}", LOG_FILE, project_dir.display()),
        );
    }
}

fn append_line(project_dir: &Path, line: &str) -> Result<(), String> {
    std::fs::create_dir_all(project_dir).map_err(|e| e.to_string())?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(project_dir.join(LOG_FILE))
        .map_err(|e| e.to_string())?;
    writeln!(file, "{line}").map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_and_an_outcome_are_two_json_lines() {
        let dir = std::env::temp_dir().join(format!("aurora-starter-log-{}", uuid::Uuid::new_v4()));
        let facts = ProjectFacts { name: "p".into(), tree: vec!["a".into()], ..ProjectFacts::default() };
        let mut record = RunRecord::new("r1", "composer-2.5-fast", &facts, "brief");
        record.tool_calls = vec![serde_json::json!({ "name": "set_starters", "input": {} })];
        write_run(&dir, &record);
        write_outcome(
            &dir,
            &OutcomeInput { run_id: Some("r1".into()), action: "clicked".into(), row_index: Some(1), title: Some("Review".into()) },
        )
        .unwrap();
        let text = std::fs::read_to_string(dir.join(LOG_FILE)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let lines: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["kind"], "run");
        assert_eq!(lines[0]["brief"]["shape"], "tree-only");
        assert_eq!(lines[0]["tool_calls"][0]["name"], "set_starters");
        assert_eq!(lines[1]["kind"], "outcome");
        assert_eq!(lines[1]["rowIndex"], 1);
    }
}
