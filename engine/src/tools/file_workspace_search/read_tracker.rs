//! Per-session "files the agent has seen" tracker.
//!
//! Backs the read-before-edit guard in [`super::file_edit`]: `file_edit`
//! refuses to surgically patch a file the agent never read (or wrote)
//! this session, because an exact `old_string` it never saw is a guess.
//! `file_read` and the writers record here on success; `file_edit`
//! consults [`was_seen`] before touching an existing file.
//!
//! ## Why a session-keyed global instead of a `ToolContext` field
//!
//! The seen-set must persist ACROSS tool calls within a session, but
//! `ToolContext` is rebuilt per call. Threading a shared handle through
//! `ToolContext` would touch ~25 construction sites. The `session_id`
//! is already on every `ToolContext`, so a process-global map keyed by
//! it gives the same per-session scoping with zero plumbing.
//!
//! `file_read` is `concurrency_safe`, so several reads in one batch DO
//! record here at the same time — the `Mutex` is load-bearing, not
//! decorative. Contention is still negligible (a `HashSet` insert per
//! read). The ordering the guard depends on is preserved regardless:
//! `file_edit` is not concurrency-safe, so a batch containing both splits
//! and the read always completes before the edit checks [`was_seen`].
//! Entries are keyed by the resolved (canonical) path string so the
//! reader and the editor agree regardless of how the model spelled the
//! path. The map grows with distinct files per session; [`clear_session`]
//! is provided for lifecycle cleanup but is not required for safety.

use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

type SeenMap = HashMap<String, HashSet<String>>;

/// The window a file was last read through: `(first_line, last_line,
/// total_lines)`, 1-based inclusive. Absent from the map means the whole file
/// was seen.
type WindowMap = HashMap<String, HashMap<String, (usize, usize, usize)>>;

type SnapshotMap = HashMap<String, HashMap<String, [u8; 32]>>;

fn snapshots() -> &'static Mutex<SnapshotMap> {
    static SNAPSHOTS: OnceLock<Mutex<SnapshotMap>> = OnceLock::new();
    SNAPSHOTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The version of each file this session last read any part of, or wrote. Unlike
/// a snapshot it says nothing about how much was seen.
fn versions() -> &'static Mutex<SnapshotMap> {
    static VERSIONS: OnceLock<Mutex<SnapshotMap>> = OnceLock::new();
    VERSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Line endings and a byte-order mark are not content anyone can lose.
fn version_of(content: &str) -> [u8; 32] {
    let text = content.strip_prefix('\u{feff}').unwrap_or(content);
    Sha256::digest(text.replace("\r\n", "\n").as_bytes()).into()
}

/// `content` is what `path` held when this session read some of it, or wrote it.
pub(crate) fn record_version(session: &str, path: &str, content: &str) {
    if session.is_empty() || path.is_empty() {
        return;
    }
    if let Ok(mut map) = versions().lock() {
        map.entry(session.into())
            .or_default()
            .insert(path.into(), version_of(content));
    }
}

/// Is `content` another version of `path` than the one this session knows?
/// `false` when it knows none: a file seen only in search results, or read
/// before Aurora was started again.
pub(crate) fn changed_since_seen(session: &str, path: &str, content: &str) -> bool {
    versions()
        .lock()
        .ok()
        .and_then(|map| map.get(session)?.get(path).copied())
        .is_some_and(|known| known != version_of(content))
}

/// Only a complete, delivered read (or a complete write) grants replace_all.
pub(crate) fn record_whole_content(session: &str, path: &str, content: &str) {
    record_whole(session, path);
    record_version(session, path, content);
    if session.is_empty() || path.is_empty() {
        return;
    }
    if let Ok(mut map) = snapshots().lock() {
        map.entry(session.into())
            .or_default()
            .insert(path.into(), Sha256::digest(content.as_bytes()).into());
    }
}

pub(crate) fn matches_content(session: &str, path: &str, content: &str) -> bool {
    let digest: [u8; 32] = Sha256::digest(content.as_bytes()).into();
    snapshots()
        .lock()
        .ok()
        .and_then(|map| map.get(session)?.get(path).copied())
        == Some(digest)
}

/// Does this conversation hold a complete read of some version of `path`?
/// Tells "the file changed since you read it" apart from "you never read it
/// whole" when replace_all is refused.
pub(crate) fn has_complete_read(session: &str, path: &str) -> bool {
    snapshots()
        .lock()
        .ok()
        .is_some_and(|map| map.get(session).is_some_and(|paths| paths.contains_key(path)))
}

pub(crate) fn record_edit(session: &str, path: &str, before: &str, after: &str) {
    if matches_content(session, path, before) {
        record_whole_content(session, path, after);
    } else {
        // An edit to a version this session has not seen keeps the other
        // changes in it, but the session still does not know them: the known
        // version stays the old one, so a whole overwrite is refused.
        let known = versions()
            .lock()
            .ok()
            .and_then(|map| map.get(session)?.get(path).copied());
        if known == Some(version_of(before)) {
            record_version(session, path, after);
        }
        record_whole(session, path);
        if let Ok(mut map) = snapshots().lock() {
            if let Some(paths) = map.get_mut(session) {
                paths.remove(path);
            }
        }
    }
}

pub(crate) fn record_window_content(
    session: &str,
    path: &str,
    content: &str,
    first: usize,
    last: usize,
    total: usize,
) {
    record(session, path);
    record_version(session, path, content);
    if matches_content(session, path, content) {
        // A narrower read of the same version cannot erase a complete read.
        record_whole(session, path);
    } else {
        if let Ok(mut map) = snapshots().lock() {
            if let Some(paths) = map.get_mut(session) {
                paths.remove(path);
            }
        }
        record_window(session, path, first, last, total);
    }
}

fn store() -> &'static Mutex<SeenMap> {
    static STORE: OnceLock<Mutex<SeenMap>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn windows() -> &'static Mutex<WindowMap> {
    static WINDOWS: OnceLock<Mutex<WindowMap>> = OnceLock::new();
    WINDOWS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn restored() -> &'static Mutex<HashSet<String>> {
    static RESTORED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    RESTORED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Add what the saved conversation shows this session saw, once per session
/// per run (see [`super::read_history`]). `load` returns resolved paths and
/// runs only the first time; returns whether it ran.
pub(crate) fn restore_once(session_id: &str, load: impl FnOnce() -> Vec<String>) -> bool {
    if session_id.is_empty() {
        return false;
    }
    let first = restored()
        .lock()
        .map(|mut done| done.insert(session_id.to_string()))
        .unwrap_or(false);
    if !first {
        return false;
    }
    for path in load() {
        record(session_id, &path);
    }
    true
}

/// Mark `resolved_path` as seen by `session_id` (read or written).
pub(crate) fn record(session_id: &str, resolved_path: &str) {
    if session_id.is_empty() || resolved_path.is_empty() {
        return;
    }
    if let Ok(mut map) = store().lock() {
        map.entry(session_id.to_string())
            .or_default()
            .insert(resolved_path.to_string());
    }
}

/// Has `session_id` read or written `resolved_path` this session?
pub(crate) fn was_seen(session_id: &str, resolved_path: &str) -> bool {
    store()
        .lock()
        .map(|map| {
            map.get(session_id)
                .is_some_and(|set| set.contains(resolved_path))
        })
        .unwrap_or(false)
}

/// Remember that `resolved_path` was only ever seen through a window.
///
/// A file read as "lines 235-250 of 1588" leaves the caller holding a view, not
/// the file. When an edit against it then matches nothing, the window is often
/// the whole story: the text being matched sits in the 1,338 lines that were
/// never returned. Recording it costs one map entry and turns a dead-end
/// failure into a specific next step. Lines are 1-based and inclusive.
pub(crate) fn record_window(
    session_id: &str,
    resolved_path: &str,
    first_line: usize,
    last_line: usize,
    total_lines: usize,
) {
    if session_id.is_empty() || resolved_path.is_empty() {
        return;
    }
    if let Ok(mut map) = windows().lock() {
        map.entry(session_id.to_string()).or_default().insert(
            resolved_path.to_string(),
            (first_line, last_line, total_lines),
        );
    }
}

/// Remember that the whole of `resolved_path` was seen, clearing any window a
/// narrower read left behind. Every writer calls this too: a file it just wrote
/// is a file it knows in full.
pub(crate) fn record_whole(session_id: &str, resolved_path: &str) {
    record(session_id, resolved_path);
    if session_id.is_empty() || resolved_path.is_empty() {
        return;
    }
    if let Ok(mut map) = windows().lock() {
        if let Some(paths) = map.get_mut(session_id) {
            paths.remove(resolved_path);
        }
    }
}

/// The window `resolved_path` was last read through, or `None` when the whole
/// file was seen (or it was never read at all).
pub(crate) fn last_window(session_id: &str, resolved_path: &str) -> Option<(usize, usize, usize)> {
    windows()
        .lock()
        .ok()
        .and_then(|map| map.get(session_id)?.get(resolved_path).copied())
}

/// `key` rewritten from under `from` to under `to`, or `None` when `key` is
/// neither `from` itself nor inside it. Compared by path component, so
/// `C:\a\b` never matches a key `C:\a\bc`.
fn moved_key(key: &str, from: &Path, to: &Path) -> Option<String> {
    let rest = Path::new(key).strip_prefix(from).ok()?;
    // `join("")` would leave a trailing separator, which is a different key.
    let moved = if rest.as_os_str().is_empty() {
        to.to_path_buf()
    } else {
        to.join(rest)
    };
    Some(moved.to_string_lossy().into_owned())
}

/// Carry every entry at or under `from` over to `to`. Entries already at or
/// under `to` are dropped first: they describe whatever lived there before,
/// and that is gone.
fn rekey_map<V>(entries: &mut HashMap<String, V>, from: &Path, to: &Path) {
    entries.retain(|key, _| moved_key(key, to, to).is_none());
    let moving: Vec<String> = entries
        .keys()
        .filter(|key| moved_key(key, from, to).is_some())
        .cloned()
        .collect();
    for key in moving {
        if let (Some(value), Some(new_key)) = (entries.remove(&key), moved_key(&key, from, to)) {
            entries.insert(new_key, value);
        }
    }
}

fn rekey_set(entries: &mut HashSet<String>, from: &Path, to: &Path) {
    entries.retain(|key| moved_key(key, to, to).is_none());
    let moving: Vec<String> = entries
        .iter()
        .filter(|key| moved_key(key, from, to).is_some())
        .cloned()
        .collect();
    for key in moving {
        entries.remove(&key);
        if let Some(new_key) = moved_key(&key, from, to) {
            entries.insert(new_key);
        }
    }
}

/// A file or folder this session moved: what it had seen at `from` it now
/// holds at `to`, files inside a moved folder included.
///
/// A move changes no content, so a read stays exactly as good as it was —
/// whole, windowed, or with its `replace_all` snapshot. Without this, a chat
/// that wrote a config, renamed it with `move_path`, then edited it was
/// refused six edits in a row with "has not been read in this chat"
/// (aurora-issues.md, 2026-10-30).
pub(crate) fn record_move(session_id: &str, from: &str, to: &str) {
    if session_id.is_empty() || from.is_empty() || to.is_empty() || from == to {
        return;
    }
    let (from, to) = (Path::new(from), Path::new(to));
    if let Ok(mut map) = store().lock() {
        if let Some(set) = map.get_mut(session_id) {
            rekey_set(set, from, to);
        }
    }
    if let Ok(mut map) = windows().lock() {
        if let Some(paths) = map.get_mut(session_id) {
            rekey_map(paths, from, to);
        }
    }
    for kept in [snapshots(), versions()] {
        if let Ok(mut map) = kept.lock() {
            if let Some(paths) = map.get_mut(session_id) {
                rekey_map(paths, from, to);
            }
        }
    }
}

/// A file or folder this session deleted: nothing at or under `path` counts as
/// seen any more.
///
/// Whatever appears there next (a build output, the user's own file, a
/// restore) is a file this chat has never seen. Keeping the old entry would
/// let `file_write` replace it unread, the exact loss the read gate exists to
/// prevent.
pub(crate) fn forget(session_id: &str, path: &str) {
    if session_id.is_empty() || path.is_empty() {
        return;
    }
    let path = Path::new(path);
    let gone = |key: &str| moved_key(key, path, path).is_some();
    if let Ok(mut map) = store().lock() {
        if let Some(set) = map.get_mut(session_id) {
            set.retain(|key| !gone(key));
        }
    }
    if let Ok(mut map) = windows().lock() {
        if let Some(paths) = map.get_mut(session_id) {
            paths.retain(|key, _| !gone(key));
        }
    }
    for kept in [snapshots(), versions()] {
        if let Ok(mut map) = kept.lock() {
            if let Some(paths) = map.get_mut(session_id) {
                paths.retain(|key, _| !gone(key));
            }
        }
    }
}

/// Drop a session's seen-set (call when a session is closed). Optional —
/// the guard is correct without it; this only reclaims memory.
pub(crate) fn clear_session(session_id: &str) {
    for kept in [snapshots(), versions()] {
        if let Ok(mut map) = kept.lock() {
            map.remove(session_id);
        }
    }
    if let Ok(mut map) = store().lock() {
        map.remove(session_id);
    }
    if let Ok(mut map) = windows().lock() {
        map.remove(session_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_reports_seen() {
        let s = "sess-record";
        assert!(!was_seen(s, "/a/b.txt"));
        record(s, "/a/b.txt");
        assert!(was_seen(s, "/a/b.txt"));
        // distinct session is isolated
        assert!(!was_seen("other", "/a/b.txt"));
    }

    #[test]
    fn clear_drops_session() {
        let s = "sess-clear";
        record(s, "/x.txt");
        assert!(was_seen(s, "/x.txt"));
        clear_session(s);
        assert!(!was_seen(s, "/x.txt"));
    }

    #[test]
    fn empty_inputs_are_noops() {
        record("", "/x");
        record("s", "");
        assert!(!was_seen("", "/x"));
        assert!(!was_seen("s", ""));
    }

    #[test]
    fn a_window_read_is_remembered_and_a_whole_read_clears_it() {
        let s = "sess-window";
        assert_eq!(last_window(s, "/big.md"), None, "never read");

        record_window(s, "/big.md", 235, 250, 1588);
        assert_eq!(last_window(s, "/big.md"), Some((235, 250, 1588)));
        assert!(
            !was_seen(s, "/big.md"),
            "a window is not a read-before-edit"
        );

        // Reading it whole retires the window — the caller now holds the file.
        record_whole(s, "/big.md");
        assert_eq!(last_window(s, "/big.md"), None);
        assert!(was_seen(s, "/big.md"));
    }

    #[test]
    fn the_latest_window_wins() {
        let s = "sess-latest";
        record_window(s, "/f.rs", 1, 100, 900);
        record_window(s, "/f.rs", 400, 500, 900);
        assert_eq!(
            last_window(s, "/f.rs"),
            Some((400, 500, 900)),
            "the caller is holding what it read last, not the union of everything"
        );
    }

    #[test]
    fn clearing_a_session_drops_its_windows_too() {
        let s = "sess-clear-windows";
        record_window(s, "/f.rs", 1, 10, 99);
        clear_session(s);
        assert_eq!(last_window(s, "/f.rs"), None);
    }
    #[test]
    fn replace_all_snapshot_tracks_content_and_edits() {
        let session = "snapshot-content";
        record_whole_content(session, "/file", "a a");
        assert!(matches_content(session, "/file", "a a"));
        assert!(!matches_content(session, "/file", "a a a"));
        record_edit(session, "/file", "a a", "b b");
        assert!(matches_content(session, "/file", "b b"));
        record_edit(session, "/file", "external edit", "replacement");
        assert!(!matches_content(session, "/file", "replacement"));
    }

    /// Native spelling under a made-up root, so the same test runs on Windows
    /// and Unix (`strip_prefix` compares by component).
    fn p(rel: &str) -> String {
        let mut path = std::env::temp_dir().join("read-tracker-moves");
        for part in rel.split('/') {
            path.push(part);
        }
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_moved_file_keeps_its_whole_read_and_snapshot() {
        let s = "sess-move-file";
        let (old, new) = (p("configs/a.yaml"), p("configs/b.yaml"));
        record_whole_content(s, &old, "steps: 1");
        record_move(s, &old, &new);
        assert!(was_seen(s, &new), "the moved file is still known");
        assert!(matches_content(s, &new, "steps: 1"), "replace_all still allowed");
        assert!(!was_seen(s, &old), "nothing is left at the old path");
        assert!(!has_complete_read(s, &old));
    }

    #[test]
    fn a_moved_file_keeps_its_window() {
        let s = "sess-move-window";
        let (old, new) = (p("big.md"), p("docs/big.md"));
        record_window(s, &old, 10, 20, 900);
        record_move(s, &old, &new);
        assert_eq!(last_window(s, &new), Some((10, 20, 900)));
        assert_eq!(last_window(s, &old), None);
    }

    #[test]
    fn a_moved_folder_carries_the_files_inside_it_and_nothing_beside_it() {
        let s = "sess-move-folder";
        let inside = p("src/inner/f.rs");
        let sibling = p("src-old/g.rs");
        record_whole_content(s, &inside, "fn f() {}");
        record(s, &sibling);
        record_move(s, &p("src"), &p("lib"));
        assert!(was_seen(s, &p("lib/inner/f.rs")));
        assert!(matches_content(s, &p("lib/inner/f.rs"), "fn f() {}"));
        assert!(!was_seen(s, &inside));
        assert!(was_seen(s, &sibling), "`src-old` is not inside `src`");
        assert!(!was_seen(s, &p("lib-old/g.rs")));
    }

    #[test]
    fn a_move_replaces_what_was_known_about_the_destination() {
        let s = "sess-move-dest";
        let (old, new) = (p("a.txt"), p("b.txt"));
        record_whole_content(s, &new, "old b");
        record_move(s, &p("never-seen.txt"), &new);
        assert!(!was_seen(s, &new), "the file now at b.txt was never read");
        assert!(!has_complete_read(s, &new));
        record(s, &old);
        record_move(s, &old, &new);
        assert!(was_seen(s, &new));
    }

    #[test]
    fn moves_stay_inside_their_own_session() {
        let (old, new) = (p("shared.txt"), p("shared2.txt"));
        record("sess-move-a", &old);
        record("sess-move-b", &old);
        record_move("sess-move-a", &old, &new);
        assert!(was_seen("sess-move-b", &old));
        assert!(!was_seen("sess-move-b", &new));
    }

    #[test]
    fn deleting_forgets_the_path_and_everything_under_it() {
        let s = "sess-forget";
        let (file, inside, beside) = (p("x.txt"), p("dir/y.txt"), p("dir2/z.txt"));
        record_whole_content(s, &file, "x");
        record_window(s, &inside, 1, 2, 3);
        record(s, &inside);
        record(s, &beside);
        forget(s, &file);
        forget(s, &p("dir"));
        assert!(!was_seen(s, &file));
        assert!(!has_complete_read(s, &file));
        assert!(!was_seen(s, &inside));
        assert_eq!(last_window(s, &inside), None);
        assert!(was_seen(s, &beside), "`dir2` is not inside `dir`");
    }

    #[test]
    fn same_version_narrow_reads_keep_complete_coverage_and_edits_clear_stale_windows() {
        let session = "coverage-content";
        record_whole_content(session, "/file", "a\nb\nc");
        record_window_content(session, "/file", "a\nb\nc", 3, 3, 3);
        assert_eq!(last_window(session, "/file"), None);
        record_window_content(session, "/file", "external\nb\nc", 3, 3, 3);
        assert_eq!(last_window(session, "/file"), Some((3, 3, 3)));
        assert!(!matches_content(session, "/file", "external\nb\nc"));
        record_edit(session, "/file", "external\nb\nc", "external\nb\nc\nd");
        assert_eq!(last_window(session, "/file"), None);
    }
}
