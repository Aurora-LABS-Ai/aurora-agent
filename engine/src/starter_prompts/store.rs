//! The last rows written for a project, and whether they still fit it.
//!
//! Kept at `<project dir>/starter-prompts.json` so a project shows its rows at
//! once when opened, after a restart too. Each set carries the fingerprint of
//! the project state it was written from; when the state has moved on (a chat
//! ended or grew, files changed, the notes changed, a run failed, the tree
//! changed) the rows are stale and a new set is written. Same fingerprint, no
//! request: opening a project ten times a day does not cost ten runs.
//!
//! The fingerprint is a hash computed and kept on this machine. Nothing in it
//! is sent anywhere. Git and notes are only part of it once the project has
//! chats, because only then are they part of the brief.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::StarterRow;
use crate::agent_runtime::session_store::SessionStore;

pub const CACHE_FILE: &str = "starter-prompts.json";
const CACHE_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cached {
    pub version: u32,
    pub fingerprint: String,
    pub generated_at: String,
    pub model: String,
    pub run_id: String,
    pub prompt_version: String,
    pub rows: Vec<StarterRow>,
}

pub fn read(project_dir: &Path) -> Option<Cached> {
    let raw = std::fs::read_to_string(project_dir.join(CACHE_FILE)).ok()?;
    let cached: Cached = serde_json::from_str(&raw).ok()?;
    (cached.version == CACHE_VERSION && !cached.rows.is_empty()).then_some(cached)
}

/// Written through a temporary file so a crash mid-write cannot leave half a
/// file that hides the rows next time.
pub fn write(project_dir: &Path, cached: &Cached) -> Result<(), String> {
    std::fs::create_dir_all(project_dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(cached).map_err(|e| e.to_string())?;
    let tmp = project_dir.join(format!("{CACHE_FILE}.tmp"));
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, project_dir.join(CACHE_FILE)).map_err(|e| e.to_string())
}

pub fn new_cache(fingerprint: String, model: &str, run_id: &str, rows: Vec<StarterRow>) -> Cached {
    Cached {
        version: CACHE_VERSION,
        fingerprint,
        generated_at: chrono::Utc::now().to_rfc3339(),
        model: model.to_string(),
        run_id: run_id.to_string(),
        prompt_version: super::PROMPT_VERSION.to_string(),
        rows,
    }
}

/// A hash of everything the brief is built from. Cheap: the chat list comes
/// from the store's index (no conversation is read), the rest is file times,
/// the folder tree and `git status`. Blocking.
pub fn fingerprint(workspace: &Path, project_dir: &Path, store: &SessionStore) -> String {
    let mut hasher = DefaultHasher::new();
    super::PROMPT_VERSION.hash(&mut hasher);
    super::brief::tree_for_fingerprint(workspace).hash(&mut hasher);

    // A chat changes when it gets messages, not when it is opened: opening one
    // moves its `updated_at`, and using that wrote a new set every time the
    // person went into a chat and back (five runs in 90 s, 2026-11-14).
    let mut chats: Vec<(String, usize)> = store
        .list_summaries()
        .unwrap_or_default()
        .into_iter()
        .filter(|s| s.archived_at.is_none())
        .map(|s| (s.id, s.message_count))
        .collect();
    chats.sort();
    for (id, messages) in &chats {
        id.hash(&mut hasher);
        messages.hash(&mut hasher);
        modified(&store.thread_dir(id).join("todos.json")).hash(&mut hasher);
    }

    if !chats.is_empty() {
        super::brief::git_state_for_fingerprint(workspace).hash(&mut hasher);
        for rel in ["CLAUDE.md", "AGENTS.md", ".knowledge/knowledge.md"] {
            modified(&workspace.join(rel)).hash(&mut hasher);
        }
        modified(&project_dir.join("background-runs.json")).hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}

fn modified(path: &Path) -> Option<u128> {
    let time = std::fs::metadata(path).ok()?.modified().ok()?;
    time.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<StarterRow> {
        vec![StarterRow {
            kind: "review".into(),
            title: "Review my changes".into(),
            prompt: "Review them".into(),
            why: "git".into(),
            chat_id: None,
        }]
    }

    #[test]
    fn a_written_set_reads_back() {
        let dir = std::env::temp_dir().join(format!("aurora-starter-cache-{}", uuid::Uuid::new_v4()));
        let cached = new_cache("abc".into(), "composer-2.5-fast", "r1", rows());
        write(&dir, &cached).unwrap();
        let back = read(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(back, Some(cached));
    }

    #[test]
    fn a_missing_or_broken_file_reads_as_nothing() {
        let dir = std::env::temp_dir().join(format!("aurora-starter-cache-{}", uuid::Uuid::new_v4()));
        assert_eq!(read(&dir), None);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(CACHE_FILE), "{ half").unwrap();
        let back = read(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(back, None);
    }

    /// Opening a chat moves its `updated_at`; that alone wrote a new set
    /// every time Alvan went into a chat and back (2026-11-14).
    #[test]
    fn opening_a_chat_does_not_move_the_fingerprint() {
        let root = std::env::temp_dir().join(format!("aurora-starter-open-{}", uuid::Uuid::new_v4()));
        let project = root.join("aurora-project");
        let workspace = root.join("ws");
        std::fs::create_dir_all(&workspace).unwrap();
        let store = SessionStore::new_project(project.clone());
        let id = "6f1c0a52-0000-4000-8000-000000000001";
        store.ensure_thread(id, Some("Drawer test".into()), Some(workspace.display().to_string())).unwrap();
        std::fs::write(
            store.session_path(id),
            "{\"role\":\"user\",\"blocks\":[{\"type\":\"text\",\"text\":\"hi\"}],\"timestamp\":0}\n",
        )
        .unwrap();
        assert_eq!(store.list_summaries().unwrap().len(), 1, "the chat is listed");
        let before = fingerprint(&workspace, &project, &store);
        std::thread::sleep(std::time::Duration::from_millis(20));
        store.touch(id).unwrap();
        let after = fingerprint(&workspace, &project, &store);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(before, after);
    }

    #[test]
    fn the_fingerprint_moves_when_the_tree_changes_and_not_otherwise() {
        let root = std::env::temp_dir().join(format!("aurora-starter-fp-{}", uuid::Uuid::new_v4()));
        let project = root.join("aurora-project");
        let workspace = root.join("ws");
        std::fs::create_dir_all(workspace.join("app")).unwrap();
        let store = SessionStore::new_project(project.clone());
        let first = fingerprint(&workspace, &project, &store);
        assert_eq!(first, fingerprint(&workspace, &project, &store), "same state, same print");
        std::fs::write(workspace.join("app/page.tsx"), "x").unwrap();
        let second = fingerprint(&workspace, &project, &store);
        let _ = std::fs::remove_dir_all(&root);
        assert_ne!(first, second);
    }
}
