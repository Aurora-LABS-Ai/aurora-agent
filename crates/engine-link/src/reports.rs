//! Sub-agent reports waiting to wake their chat (today's
//! `useIdleSubagentReport.ts` over the engine's wake outbox).
//!
//! A report for a parent that is replying rides that reply, and the engine
//! sees to it. One for an idle parent is announced (`agent_subagent`, `report`)
//! and waits for a window to start a turn with it. This end keeps what waits,
//! on disk, so a report is not lost when the window closes; starts the turn;
//! and claims the report once the turn has it. The window says when a chat is
//! free to be woken. A stopped parent is woken too, as today: its sub-agents
//! run on after a Stop, and their work was asked for.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use aurora_host::Host as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{gate, Attachments, EngineLink};

/// How long a report that could not be sent waits before it is tried again.
const TRY_AGAIN: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub chat: String,
    /// Its place in the engine's outbox. `None` for one kept from an earlier
    /// run, whose outbox is gone.
    #[serde(skip)]
    pub wake_id: Option<u64>,
    /// `{agentId, name, status}`.
    pub agent: Value,
    /// The one line the chat shows.
    pub summary: String,
    /// What the model reads.
    pub detail: String,
    pub queued_at_ms: i64,
}

impl Report {
    /// The engine's `agent_subagent` event, when it is a report to an idle
    /// parent.
    pub fn of(event: &Value) -> Option<Self> {
        if event["type"] != "report" {
            return None;
        }
        let text = |key: &str| event[key].as_str().filter(|s| !s.is_empty()).map(str::to_string);
        Some(Self {
            chat: text("parentThreadId")?,
            wake_id: event["wakeId"].as_u64(),
            agent: event["agent"].clone(),
            summary: text("summary")?,
            detail: text("detail")?,
            queued_at_ms: event["emittedAt"]
                .as_i64()
                .unwrap_or_else(|| chrono::Utc::now().timestamp_millis()),
        })
    }

    /// Whether `other` is this same report, however it arrived.
    fn same(&self, other: &Self) -> bool {
        self.chat == other.chat && self.detail == other.detail
    }
}

/// What waits, oldest first.
#[derive(Default)]
pub struct Reports {
    file: Option<PathBuf>,
    waiting: Vec<Report>,
    /// Being sent right now: not handed out again.
    out: Vec<Report>,
    /// Not before then.
    held: Vec<(Report, Instant)>,
}

impl Reports {
    /// With what an earlier run left in `file`. A file that cannot be read is
    /// said, and left where it is.
    pub fn load(file: Option<PathBuf>) -> (Self, Option<String>) {
        let mut problem = None;
        let waiting = match file.as_ref().map(std::fs::read_to_string) {
            Some(Ok(words)) => serde_json::from_str(&words).unwrap_or_else(|error| {
                problem = Some(format!("the waiting sub-agent reports were not read: {error}"));
                Vec::new()
            }),
            Some(Err(error)) if error.kind() != std::io::ErrorKind::NotFound => {
                problem = Some(format!("the waiting sub-agent reports were not read: {error}"));
                Vec::new()
            }
            _ => Vec::new(),
        };
        let file = if problem.is_some() { None } else { file };
        (Self { file, waiting, ..Self::default() }, problem)
    }

    /// Keep a report that has come in. One already held is not kept twice.
    pub fn take_in(&mut self, report: Report) -> Result<(), String> {
        if self.waiting.iter().chain(&self.out).any(|held| held.same(&report)) {
            return Ok(());
        }
        self.waiting.push(report);
        self.save()
    }

    /// The chats something waits for, each once.
    pub fn chats(&self) -> Vec<String> {
        let mut chats: Vec<String> = Vec::new();
        for report in &self.waiting {
            if !chats.contains(&report.chat) {
                chats.push(report.chat.clone());
            }
        }
        chats
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// The oldest report of `chat`, marked as being sent. One at a time for a
    /// chat: each starts a turn of its own.
    pub fn take(&mut self, chat: &str) -> Option<Report> {
        if self.out.iter().any(|report| report.chat == chat) {
            return None;
        }
        self.held.retain(|(_, until)| Instant::now() < *until);
        let at = self.waiting.iter().position(|report| report.chat == chat)?;
        if self.held.iter().any(|(held, _)| held.same(&self.waiting[at])) {
            return None;
        }
        let report = self.waiting.remove(at);
        self.out.push(report.clone());
        Some(report)
    }

    /// The turn has it, or the chat had read it already.
    pub fn done(&mut self, report: &Report) -> Result<(), String> {
        self.out.retain(|held| !held.same(report));
        self.save()
    }

    /// It could not be sent: back to the front, to be tried again later.
    pub fn failed(&mut self, report: Report) {
        self.out.retain(|held| !held.same(&report));
        self.held.push((report.clone(), Instant::now() + TRY_AGAIN));
        self.waiting.insert(0, report);
    }

    /// What is being sent stays on disk until the turn has it.
    fn save(&self) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let all: Vec<&Report> = self.out.iter().chain(&self.waiting).collect();
        let words = serde_json::to_string(&all).map_err(|e| e.to_string())?;
        let folder = file.parent().ok_or("no folder for the waiting reports")?;
        let beside = file.with_extension("tmp");
        std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(&beside, words))
            .and_then(|()| std::fs::rename(&beside, file))
            .map_err(|e| format!("a waiting sub-agent report was not kept on disk: {e}"))
    }
}

/// What became of a report.
#[derive(Debug, PartialEq)]
pub enum Woken {
    /// A turn carries it now.
    Sent(String),
    /// Its chat has it already, or is gone: no turn.
    NotNeeded,
}

/// Whether the saved chat shows that its model has read this report: it
/// arrived during a reply or woke an earlier one, or the model asked for the
/// finished agent's output after the report was made.
fn already_read(messages: &Value, report: &Report) -> bool {
    let detail = report.detail.as_str();
    let agent = report.agent["agentId"].as_str().unwrap_or_default();
    let finished = matches!(report.agent["status"].as_str(), Some("completed" | "failed" | "killed"));
    messages.as_array().into_iter().flatten().any(|message| {
        let carried = message["timeline"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|entry| entry["kind"] == "agent_report" && entry["detail"] == detail);
        let after = message["timestamp"]
            .as_str()
            .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
            .is_some_and(|at| at.timestamp_millis() >= report.queued_at_ms);
        let asked = finished
            && after
            && message["tool_calls"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|call| call["name"] == "get_task_output")
                .filter_map(|call| serde_json::from_str::<Value>(call["result"].as_str()?).ok())
                .any(|result| {
                    result["agentId"] == agent
                        && matches!(result["status"].as_str(), Some("completed" | "failed" | "killed"))
                });
        carried || asked
    })
}

impl EngineLink {
    /// Start `report`'s turn in its chat with `model`, unless the chat has
    /// read it, and take it out of the engine's outbox. `project_root` is
    /// empty for an Aurora Chat. An error means nothing was sent.
    pub async fn wake_with_report(
        &self,
        project_root: &str,
        report: &Report,
        model: &str,
    ) -> Result<Woken> {
        let saved = self
            .call("thread_load", json!({ "threadId": report.chat }))
            .await
            .map_err(|e| anyhow!(e))
            .context("the chat to wake could not be read")?;
        let woken = if saved.is_null() || already_read(&saved["messages"], report) {
            Woken::NotNeeded
        } else {
            let root = Some(project_root).filter(|root| !root.is_empty());
            let attached = Attachments::default();
            let turn = self.start_turn(
                root,
                &report.chat,
                &report.detail,
                model,
                attached,
                Some(report),
            );
            Woken::Sent(gate::with_model(Arc::new(self.clone()), model, turn).await?.0)
        };
        if let Some(wake_id) = report.wake_id {
            let args = json!({ "parentThreadId": report.chat, "wakeId": wake_id });
            // Unclaimed only means the engine would still list it: the turn
            // has it either way.
            if let Err(error) = self.call("agent_subagent_claim", args).await {
                aurora_lib::native::log_warn(
                    "subagents.wake",
                    &format!("a delivered report was not claimed: {error}"),
                );
            }
        }
        Ok(woken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(chat: &str, detail: &str) -> Report {
        Report {
            chat: chat.into(),
            wake_id: Some(1),
            agent: json!({"agentId": "a1", "status": "completed"}),
            summary: "Agent finished".into(),
            detail: detail.into(),
            queued_at_ms: 1_000,
        }
    }

    #[test]
    fn what_waits_is_kept_on_disk_until_a_turn_has_it() {
        let folder = std::env::temp_dir().join(format!("aurora-reports-{}", std::process::id()));
        let file = folder.join("waiting.json");
        let (mut reports, problem) = Reports::load(Some(file.clone()));
        assert_eq!(problem, None);
        reports.take_in(report("c", "one")).unwrap();
        reports.take_in(report("c", "one")).unwrap();
        reports.take_in(report("c", "two")).unwrap();
        let first = reports.take("c").expect("the oldest");
        assert_eq!(first.detail, "one");
        assert_eq!(reports.take("c"), None, "one at a time for a chat");
        // The window closes while it is being sent: both are still there.
        let (again, _) = Reports::load(Some(file.clone()));
        assert_eq!(again.waiting.len(), 2);
        assert_eq!(again.waiting[0].wake_id, None, "that outbox is gone");
        reports.done(&first).unwrap();
        let second = reports.take("c").expect("the next");
        reports.failed(second);
        assert_eq!(reports.take("c"), None, "not again at once");
        let (left, _) = Reports::load(Some(file));
        assert_eq!(left.waiting.len(), 1);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_report_the_chat_has_read_wakes_nothing() {
        let wanted = report("c", "the report");
        let at = "1970-01-01T00:00:02Z";
        let carried = json!([{"timestamp": at,
            "timeline": [{"kind": "agent_report", "detail": "the report"}]}]);
        let asked = json!([{"timestamp": at, "tool_calls": [{"name": "get_task_output",
            "result": "{\"agentId\":\"a1\",\"status\":\"completed\"}"}]}]);
        assert!(already_read(&carried, &wanted));
        assert!(already_read(&asked, &wanted));
        // Still running then, another agent, or read before this report.
        for other in [
            json!([{"timestamp": at, "tool_calls": [{"name": "get_task_output",
                "result": "{\"agentId\":\"a1\",\"status\":\"running\"}"}]}]),
            json!([{"timestamp": "1970-01-01T00:00:00Z", "tool_calls": [{"name": "get_task_output",
                "result": "{\"agentId\":\"a1\",\"status\":\"completed\"}"}]}]),
            json!([{"timestamp": at, "timeline": [{"kind": "agent_report", "detail": "another"}]}]),
        ] {
            assert!(!already_read(&other, &wanted), "{other}");
        }
    }
}
