//! Blocks a conversation sends unchanged for its whole life, kept on disk
//! beside the conversation.
//!
//! Two blocks are rendered once when a project conversation starts and must
//! then be byte-identical on every request, because they sit at the head of
//! what the provider caches: `<repo_map>` (with the project notes) on the
//! first user message, and `<machine_tools>` in the system prompt. One
//! changed byte there and the provider bills the whole conversation again.
//! (Aurora Chat's `<memory>` is left as it was, Alvan's call: those chats
//! are short.)
//!
//! They used to be kept in the memory of the process that rendered them,
//! with the note "a restart clears this, which is fine: provider caches
//! expire in minutes". Neither half holds any more:
//!
//! - **Caches live an hour** on the Claude subscription (since 2026-11-01).
//! - **Two programs share a chat.** The terminal app runs its own engine
//!   (since 2026-12-10), so a chat started there and continued in the desktop
//!   app is built by a second process, which rendered its own map: after the
//!   agent's edits the folder tree and the notes' line counts had changed.
//!   Measured on Alvan's chat `42a571ef` (2026-12-11): the last request from
//!   the terminal read 409,171 tokens from the cache; the first from the app,
//!   22 minutes later and well inside the hour, read 31,897 (the tools and
//!   the system prompt) and wrote 358,637 again, $1.79 for one request.
//!
//! So the block is written to the conversation's own folder the first time
//! it is rendered (`prefix-blocks.json`, deleted with the conversation), and
//! every process reads it from there before it would render one. Not inside
//! `conversation.jsonl`: its lines are what the window draws and what a
//! summary rewrites, and these bytes have to outlive both.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use serde_json::{Map, Value};

use crate::agent_runtime::session_store::StoreLayout;

/// The first user message's `<repo_map>` and project notes.
pub(super) const REPO_MAP: &str = "repoMap";
/// The system prompt's `<machine_tools>`.
pub(super) const MACHINE_TOOLS: &str = "machineTools";

/// This process's copy, by conversation and block: the file is read once.
/// `None` inside: the conversation decided to send nothing there.
static IN_MEMORY: RwLock<Option<HashMap<(String, &'static str), Option<String>>>> = RwLock::new(None);

/// The file that holds `thread_id`'s kept blocks under a store root.
pub(super) fn file_in(root: &Path, thread_id: &str, layout: StoreLayout) -> PathBuf {
    crate::agent_runtime::session_store::prefix_blocks_path_in(root, thread_id, layout)
}

fn remembered(thread_id: &str, key: &'static str) -> Option<Option<String>> {
    let guard = IN_MEMORY.read().ok()?;
    guard.as_ref()?.get(&(thread_id.to_string(), key)).cloned()
}

fn remember(thread_id: &str, key: &'static str, block: &Option<String>) {
    if let Ok(mut guard) = IN_MEMORY.write() {
        guard.get_or_insert_with(HashMap::new).insert((thread_id.to_string(), key), block.clone());
    }
}

/// What the conversation's file says about `key`: `Some(block)` when it was
/// decided (the block itself may be "nothing"), `None` when the file does
/// not say.
fn on_disk(file: &Path, key: &str) -> Option<Option<String>> {
    let raw = std::fs::read_to_string(file).ok()?;
    let saved: Map<String, Value> = match serde_json::from_str(&raw) {
        Ok(saved) => saved,
        Err(error) => {
            crate::logging::log_warn("agent_runtime.kept_blocks", &format!("{} could not be read ({error}); its blocks are rendered again", file.display()));
            return None;
        }
    };
    match saved.get(key)? {
        Value::String(block) => Some(Some(block.clone())),
        Value::Null => Some(None),
        _ => None,
    }
}

/// Add `key` to the conversation's file, keeping what it already holds. The
/// file is written whole to a temporary name and moved into place, so a
/// reader in another process never sees half of it.
fn write(file: &Path, key: &str, block: &Option<String>) -> std::io::Result<()> {
    let mut saved: Map<String, Value> = std::fs::read_to_string(file).ok().and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
    saved.insert(key.to_string(), block.clone().map_or(Value::Null, Value::String));
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let temporary = file.with_extension("json.tmp");
    std::fs::write(&temporary, serde_json::to_vec(&saved)?)?;
    std::fs::rename(&temporary, file)
}

/// The block `key` of conversation `thread_id`: the one it already sent
/// (from this process's memory, else from the conversation's file), or,
/// the first time, what `render` makes now, which is then kept.
///
/// `render` answers `None` when it cannot decide yet (a conversation with no
/// project attached so far, an index that failed to load): nothing is kept,
/// and the next request asks again. `Some(None)` is a decision: this
/// conversation sends nothing there, and that is kept too.
///
/// `file` is `None` for a runtime with no store (tests, a one-off request):
/// the block is then kept for this process only, as before.
pub(super) fn kept(file: Option<&Path>, thread_id: &str, key: &'static str, render: impl FnOnce() -> Option<Option<String>>) -> Option<String> {
    if let Some(block) = remembered(thread_id, key) {
        return block;
    }
    if let Some(block) = file.and_then(|file| on_disk(file, key)) {
        remember(thread_id, key, &block);
        return block;
    }
    let block = render()?;
    remember(thread_id, key, &block);
    if let Some(file) = file {
        // Kept in memory either way; without the file only another process
        // (or this one after a restart) would render its own.
        if let Err(error) = write(file, key, &block) {
            crate::logging::log_warn("agent_runtime.kept_blocks", &format!("could not save the {key} block to {}: {error}", file.display()));
        }
    }
    block
}

/// Forget this process's copies of `thread_id`'s blocks, as a second process
/// (or this one after a restart) meets the conversation: with nothing in
/// memory. Only that conversation's, so tests running side by side do not
/// take each other's.
#[cfg(test)]
pub(super) fn forget_in_memory(thread_id: &str) {
    if let Ok(mut guard) = IN_MEMORY.write() {
        if let Some(blocks) = guard.as_mut() {
            blocks.retain(|(thread, _), _| thread != thread_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_is_rendered_once_and_every_later_process_reads_the_same_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let file = file_in(dir.path(), "kept-1", StoreLayout::Folder);
        let first = kept(Some(&file), "kept-1", REPO_MAP, || Some(Some("<repo_map>at the start</repo_map>".into())));
        assert_eq!(first.as_deref(), Some("<repo_map>at the start</repo_map>"));
        assert!(file.ends_with("kept-1/prefix-blocks.json") && file.exists());

        // The same process, later: never rendered again.
        let again = kept(Some(&file), "kept-1", REPO_MAP, || panic!("rendered twice"));
        assert_eq!(again, first);

        // Another process: nothing in memory, the project has changed since.
        forget_in_memory("kept-1");
        let elsewhere = kept(Some(&file), "kept-1", REPO_MAP, || Some(Some("<repo_map>after the edits</repo_map>".into())));
        assert_eq!(elsewhere, first, "the conversation keeps the map it started with");
    }

    #[test]
    fn nothing_to_send_is_a_decision_and_cannot_decide_yet_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let file = file_in(dir.path(), "kept-2", StoreLayout::Folder);
        assert_eq!(kept(Some(&file), "kept-2", MACHINE_TOOLS, || None), None);
        assert!(!file.exists(), "undecided: nothing is kept");
        assert_eq!(kept(Some(&file), "kept-2", MACHINE_TOOLS, || Some(None)), None);
        forget_in_memory("kept-2");
        assert_eq!(kept(Some(&file), "kept-2", MACHINE_TOOLS, || panic!("it was decided: nothing")), None);
    }

    #[test]
    fn the_blocks_of_one_conversation_share_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = file_in(dir.path(), "kept-3", StoreLayout::Flat);
        kept(Some(&file), "kept-3", REPO_MAP, || Some(Some("map".into())));
        kept(Some(&file), "kept-3", MACHINE_TOOLS, || Some(Some("tools".into())));
        forget_in_memory("kept-3");
        assert_eq!(kept(Some(&file), "kept-3", REPO_MAP, || panic!("kept")).as_deref(), Some("map"));
        assert_eq!(kept(Some(&file), "kept-3", MACHINE_TOOLS, || panic!("kept")).as_deref(), Some("tools"));
        assert!(file.ends_with("kept-3.prefix-blocks.json"));
    }

    #[test]
    fn with_no_store_the_block_is_still_kept_for_this_process() {
        let first = kept(None, "kept-4", MACHINE_TOOLS, || Some(Some("<machine_tools>git</machine_tools>".into())));
        assert_eq!(kept(None, "kept-4", MACHINE_TOOLS, || panic!("kept")), first);
    }
}
