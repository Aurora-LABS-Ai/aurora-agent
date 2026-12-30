//! The background runs a project has had: the list under the composer.
//!
//! One file per project folder, `projects/<slug>/background-runs.json`. A run
//! is written here when it becomes a background run (a `shell_spawn` that is
//! still running after its startup window, or a command someone pressed "Run
//! in background" on), settled when it ends, and removed when the person
//! dismisses it.
//!
//! The list used to be a window-side cache keyed by conversation, with every
//! running process shown in every project. A run started in project A then sat
//! under project B's composer, and its stop button told B's agent about a
//! process it never started. Filing each run under the project folder its
//! conversation lives in makes the project the scope: B's list is B's file,
//! and A's runs are not in it.
//!
//! The in-memory ledger (`streams::ACTIVE_COMMAND_STREAMS`) still decides what
//! is actually running. [`list`] settles any row the file calls "running" that
//! the ledger no longer has, which is what a run looks like after Aurora was
//! closed (its job object ended it) or after an ending nobody recorded.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::host_events::Events;

/// The file's name inside a project folder.
pub const FILE_NAME: &str = "background-runs.json";

/// Event carrying a project's whole list after any change to it.
pub const CHANGED_EVENT: &str = "background-runs-changed";

/// Finished runs kept per project. Running ones are never dropped.
pub const MAX_FINISHED: usize = 30;

const FORMAT_VERSION: u32 = 1;

/// One write at a time across every project. The files are tiny and writes
/// are rare (a start, an ending, a dismiss), so one lock is simpler than one
/// per file and cannot interleave two read-modify-writes of the same file.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Running,
    /// Something ended it: the person, the agent's `shell_kill`, a timeout, or
    /// the turn it belonged to.
    Stopped,
    /// It ended by itself.
    Exited,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundRun {
    /// Id accepted by `shell_kill` and `cancel_command_stream`.
    pub process_id: String,
    pub request_id: String,
    /// The conversation that started it. A stop or an ending is told to this
    /// conversation, never to whichever one is on screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    pub title: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_file: Option<String>,
    pub started_at_ms: u64,
    pub status: RunStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at_ms: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunsFile {
    version: u32,
    runs: Vec<BackgroundRun>,
}

/// What the window receives: the project folder the list belongs to, and the
/// list. The folder is the key, so the window never has to work out a slug.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRuns {
    pub project_dir: String,
    pub runs: Vec<BackgroundRun>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// The project folder a runs file sits in.
fn project_dir_of(path: &Path) -> String {
    path.parent()
        .map(|dir| dir.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn read(path: &Path) -> io::Result<Vec<BackgroundRun>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice::<RunsFile>(&bytes)
            .map(|file| file.runs)
            .map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}: {e}", path.display()),
                )
            }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

fn write(path: &Path, runs: &[BackgroundRun]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let body = serde_json::to_vec_pretty(&RunsFile {
        version: FORMAT_VERSION,
        runs: runs.to_vec(),
    })?;
    let tmp = path.with_extension(format!("json.{}.tmp", uuid::Uuid::new_v4()));
    let result = fs::write(&tmp, body).and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Keep every running row and the newest [`MAX_FINISHED`] finished ones, in
/// start order.
fn prune(runs: &mut Vec<BackgroundRun>) {
    runs.sort_by_key(|run| run.started_at_ms);
    let finished = runs
        .iter()
        .filter(|run| run.status != RunStatus::Running)
        .count();
    let mut drop = finished.saturating_sub(MAX_FINISHED);
    runs.retain(|run| {
        if drop > 0 && run.status != RunStatus::Running {
            drop -= 1;
            return false;
        }
        true
    });
}

/// Read, change, write, announce. `change` answers whether it changed
/// anything; an unchanged file is neither written nor announced.
fn modify<T>(
    path: &Path,
    events: Option<&Events>,
    change: impl FnOnce(&mut Vec<BackgroundRun>) -> (bool, T),
) -> io::Result<T> {
    let _guard = WRITE_LOCK
        .lock()
        .map_err(|_| io::Error::other("background runs lock poisoned"))?;
    let mut runs = read(path)?;
    let (changed, answer) = change(&mut runs);
    if changed {
        prune(&mut runs);
        write(path, &runs)?;
        announce(path, events, runs);
    }
    Ok(answer)
}

fn announce(path: &Path, events: Option<&Events>, runs: Vec<BackgroundRun>) {
    let Some(events) = events else { return };
    let payload = ProjectRuns {
        project_dir: project_dir_of(path),
        runs,
    };
    if let Err(error) = <dyn crate::host_events::EventSink>::emit(events.as_ref(), CHANGED_EVENT, payload) {
        crate::logging::log_warn("shell.background", &error);
    }
}

/// File `run` as running. Idempotent on the process id: a second record (a
/// double-click on "Run in background") keeps the first start time.
pub fn record_running(path: &Path, events: Option<&Events>, run: BackgroundRun) -> io::Result<()> {
    modify(path, events, |runs| {
        if let Some(existing) = runs.iter_mut().find(|r| r.process_id == run.process_id) {
            if existing.status != RunStatus::Running {
                // It already ended (the ending raced the record). The ending
                // is the truer account; leave it.
                return (false, ());
            }
            let started_at_ms = existing.started_at_ms;
            *existing = BackgroundRun { started_at_ms, ..run };
        } else {
            runs.push(run);
        }
        (true, ())
    })
}

/// Settle a run that ended. Returns the row when this project lists it, which
/// is how the caller knows it was a background run at all. First settle wins:
/// a stop is followed by the stream's own ending, and the stop is the truer
/// account of what happened.
pub fn settle(
    path: &Path,
    events: Option<&Events>,
    process_id: &str,
    status: RunStatus,
    exit_code: Option<i32>,
) -> io::Result<Option<BackgroundRun>> {
    modify(path, events, |runs| {
        let Some(run) = runs.iter_mut().find(|r| r.process_id == process_id) else {
            return (false, None);
        };
        if run.status != RunStatus::Running {
            return (false, Some(run.clone()));
        }
        run.status = status;
        run.exit_code = exit_code;
        run.ended_at_ms = Some(now_ms());
        (true, Some(run.clone()))
    })
}

/// Remove a finished run the person dismissed. A running one is refused: its
/// row is the only stop button it has.
pub fn dismiss(path: &Path, events: Option<&Events>, process_id: &str) -> Result<(), String> {
    modify(path, events, |runs| {
        let Some(index) = runs.iter().position(|r| r.process_id == process_id) else {
            return (false, Ok(()));
        };
        if runs[index].status == RunStatus::Running {
            return (false, Err("This process is still running. Stop it first.".to_string()));
        }
        runs.remove(index);
        (true, Ok(()))
    })
    .map_err(|e| format!("could not update {}: {e}", path.display()))?
}

/// The project's runs, with any "running" row the ledger no longer has
/// settled as exited (its exit code is unknown, so none is claimed).
pub fn list(path: &Path, events: Option<&Events>, is_live: impl Fn(&str) -> bool) -> io::Result<ProjectRuns> {
    let runs = modify(path, events, |runs| {
        let mut changed = false;
        for run in runs.iter_mut() {
            if run.status == RunStatus::Running && !is_live(&run.process_id) {
                run.status = RunStatus::Exited;
                run.exit_code = None;
                run.ended_at_ms = Some(now_ms());
                changed = true;
            }
        }
        (changed, ())
    })
    .and_then(|()| read(path))?;
    Ok(ProjectRuns {
        project_dir: project_dir_of(path),
        runs,
    })
}

/// Where a project folder keeps its runs.
#[must_use]
pub fn file_in(project_dir: &Path) -> PathBuf {
    project_dir.join(FILE_NAME)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: &str, started: u64) -> BackgroundRun {
        BackgroundRun {
            process_id: id.to_string(),
            request_id: id.to_string(),
            thread_id: Some("thread-a".to_string()),
            title: format!("run {id}"),
            command: "pnpm dev".to_string(),
            cwd: None,
            output_file: None,
            started_at_ms: started,
            status: RunStatus::Running,
            exit_code: None,
            ended_at_ms: None,
        }
    }

    #[test]
    fn a_run_is_recorded_settled_and_dismissed_in_its_own_project_file() {
        let root = tempfile::tempdir().unwrap();
        let a = file_in(&root.path().join("project-a"));
        let b = file_in(&root.path().join("project-b"));

        record_running(&a, None, run("bg-1", 1)).unwrap();
        assert_eq!(read(&a).unwrap().len(), 1);
        assert!(read(&b).unwrap().is_empty(), "project B never sees A's run");

        // Not listed in B: settling it there reports "not a background run".
        assert!(settle(&b, None, "bg-1", RunStatus::Stopped, None).unwrap().is_none());

        let settled = settle(&a, None, "bg-1", RunStatus::Stopped, None).unwrap().unwrap();
        assert_eq!(settled.status, RunStatus::Stopped);
        assert_eq!(settled.thread_id.as_deref(), Some("thread-a"));

        // The stream's own ending arrives after the stop; the stop stays.
        let again = settle(&a, None, "bg-1", RunStatus::Exited, Some(1)).unwrap().unwrap();
        assert_eq!(again.status, RunStatus::Stopped);
        assert_eq!(again.exit_code, None);

        dismiss(&a, None, "bg-1").unwrap();
        assert!(read(&a).unwrap().is_empty());
    }

    #[test]
    fn a_running_row_cannot_be_dismissed() {
        let root = tempfile::tempdir().unwrap();
        let path = file_in(root.path());
        record_running(&path, None, run("bg-1", 1)).unwrap();
        assert!(dismiss(&path, None, "bg-1").is_err());
        assert_eq!(read(&path).unwrap().len(), 1);
    }

    #[test]
    fn a_record_after_the_ending_does_not_bring_the_run_back() {
        let root = tempfile::tempdir().unwrap();
        let path = file_in(root.path());
        record_running(&path, None, run("bg-1", 1)).unwrap();
        settle(&path, None, "bg-1", RunStatus::Exited, Some(0)).unwrap();
        record_running(&path, None, run("bg-1", 5)).unwrap();
        let rows = read(&path).unwrap();
        assert_eq!(rows[0].status, RunStatus::Exited);
        assert_eq!(rows[0].started_at_ms, 1);
    }

    #[test]
    fn listing_settles_rows_the_ledger_no_longer_has() {
        let root = tempfile::tempdir().unwrap();
        let path = file_in(root.path());
        record_running(&path, None, run("bg-alive", 1)).unwrap();
        record_running(&path, None, run("bg-gone", 2)).unwrap();

        let listed = list(&path, None, |id| id == "bg-alive").unwrap();
        let status = |id: &str| listed.runs.iter().find(|r| r.process_id == id).unwrap().status;
        assert_eq!(status("bg-alive"), RunStatus::Running);
        assert_eq!(status("bg-gone"), RunStatus::Exited);
        assert_eq!(listed.project_dir, root.path().to_string_lossy());
        // And it is written down, not only answered.
        assert_eq!(
            read(&path).unwrap().iter().find(|r| r.process_id == "bg-gone").unwrap().status,
            RunStatus::Exited
        );
    }

    #[test]
    fn old_finished_runs_are_dropped_but_running_ones_never_are() {
        let root = tempfile::tempdir().unwrap();
        let path = file_in(root.path());
        record_running(&path, None, run("bg-live", 0)).unwrap();
        for i in 1..=(MAX_FINISHED as u64 + 5) {
            let id = format!("bg-{i}");
            record_running(&path, None, run(&id, i)).unwrap();
            settle(&path, None, &id, RunStatus::Exited, Some(0)).unwrap();
        }
        let rows = read(&path).unwrap();
        assert_eq!(rows.len(), MAX_FINISHED + 1);
        assert!(rows.iter().any(|r| r.process_id == "bg-live"));
        assert!(!rows.iter().any(|r| r.process_id == "bg-1"), "oldest finished dropped");
    }

    #[test]
    fn a_damaged_file_is_an_error_not_an_empty_list() {
        let root = tempfile::tempdir().unwrap();
        let path = file_in(root.path());
        fs::write(&path, b"{ not json").unwrap();
        assert!(list(&path, None, |_| false).is_err());
        assert!(record_running(&path, None, run("bg-1", 1)).is_err());
        // The damaged file is left for a person to look at, not overwritten.
        assert_eq!(fs::read(&path).unwrap(), b"{ not json");
    }
}
