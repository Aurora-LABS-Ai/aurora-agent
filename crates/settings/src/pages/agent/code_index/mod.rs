//! The Code index tab (today's `CodeIndexCard.tsx` and `code-index/`): the
//! open project's index, the folders in it, search limits, and every saved
//! index on this computer.

mod folders;
mod limits;
mod project;
mod storage;

use std::collections::BTreeSet;
use std::time::Duration;

use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{json, Value};

use super::folder_tree as tree;
use super::Agent;
use crate::block::{setting, Block, Setting};
use crate::commands::{self, BuildJob, BuildSnapshot, FolderList, StoredIndex};
use crate::store::Store;

const TAB: &str = "code-index";
/// How often a running build is asked how far it is.
const POLL: Duration = Duration::from_secs(1); // theme-exempt: how often to ask, not motion

fn building(job: Option<&BuildJob>) -> bool {
    job.is_some_and(|j| matches!(j.phase.as_str(), "queued" | "indexing" | "saving"))
}

pub(super) fn size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)
    } else {
        format!("{:.1} GB", bytes as f64 / 1024.0 / 1024.0 / 1024.0)
    }
}

/// 12345 → "12,345".
fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (at, c) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn progress_words(job: &BuildJob) -> String {
    match job.phase.as_str() {
        "queued" => "Waiting for another build to finish…".into(),
        "indexing" if job.total_files > 0 => {
            let source = job
                .current_source
                .as_ref()
                .map(|s| format!(" {s}"))
                .unwrap_or_default();
            format!(
                "{} of {} files checked.{source}",
                count(job.completed_files),
                count(job.total_files)
            )
        }
        "indexing" => "Reading project files…".into(),
        "saving" => "Saving the index…".into(),
        "complete" => "Built.".into(),
        "cancelled" => "Stopped. The index from before is kept.".into(),
        "interrupted" => "Aurora closed during this build. Build it again.".into(),
        _ => job
            .error
            .clone()
            .unwrap_or_else(|| "The build failed. Rebuild to try again.".into()),
    }
}

fn project_name(workspace: &str) -> String {
    workspace
        .replace('\\', "/")
        .split('/')
        .filter(|p| !p.is_empty())
        .next_back()
        .unwrap_or(workspace)
        .to_string()
}

fn when(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%-d %b %Y, %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

fn excluded(snapshot: &BuildSnapshot) -> Vec<String> {
    snapshot
        .settings
        .get("excludedFolders")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

fn whole(snapshot: &BuildSnapshot, key: &str, fallback: u64) -> u64 {
    snapshot
        .settings
        .get(key)
        .and_then(Value::as_u64)
        .unwrap_or(fallback)
}

/// What the tab does to the engine.
#[derive(Clone)]
enum Act {
    Save(serde_json::Map<String, Value>),
    /// Save the settings, then build. A failed save stops there.
    SaveAndBuild(serde_json::Map<String, Value>),
    Build,
    Cancel,
}

pub(super) struct CodeIndex {
    workspace: Option<String>,
    snapshot: Option<BuildSnapshot>,
    read_error: Option<String>,
    action_error: Option<String>,
    busy: bool,
    polling: bool,
    on_screen: bool,
    folders: Option<Result<FolderList, String>>,
    /// The ticked state, not saved until "Save and index again".
    draft: Vec<String>,
    open: BTreeSet<String>,
    results: Entity<ui::InputState>,
    bytes: Entity<ui::InputState>,
    /// Saved limits waiting to be put in the fields.
    limits: Option<(u64, u64)>,
    storage: Option<Vec<StoredIndex>>,
    storage_note: Option<(bool, String)>,
    reading_storage: bool,
    /// The list of saved indexes is unfolded.
    storage_open: bool,
    find: Entity<ui::InputState>,
}

impl CodeIndex {
    pub fn new(window: &mut Window, cx: &mut Context<Agent>) -> Self {
        let results = cx.new(|cx| ui::InputState::new(window, cx));
        let bytes = cx.new(|cx| ui::InputState::new(window, cx));
        let find = cx.new(|cx| {
            ui::InputState::new(window, cx).placeholder("Search projects")
        });
        for field in [&results, &bytes, &find] {
            cx.subscribe(field, |_, _, event: &ui::InputEvent, cx| {
                if matches!(event, ui::InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
        }
        Self {
            workspace: None,
            snapshot: None,
            read_error: None,
            action_error: None,
            busy: false,
            polling: false,
            on_screen: false,
            folders: None,
            draft: Vec::new(),
            open: BTreeSet::new(),
            results,
            bytes,
            limits: None,
            storage: None,
            storage_note: None,
            reading_storage: false,
            storage_open: false,
            find,
        }
    }

    pub fn set_workspace(&mut self, root: Option<String>, cx: &mut Context<Agent>) {
        if self.workspace == root {
            return;
        }
        self.workspace = root;
        self.snapshot = None;
        self.read_error = None;
        self.action_error = None;
        self.folders = None;
        self.draft.clear();
        self.open.clear();
        cx.notify();
    }

    pub fn sync(&mut self, window: &mut Window, cx: &mut Context<Agent>) {
        if let Some((results, bytes)) = self.limits.take() {
            self.results.update(cx, |s, cx| {
                s.set_value(results.to_string(), window, cx)
            });
            self.bytes
                .update(cx, |s, cx| s.set_value(bytes.to_string(), window, cx));
        }
    }

    /// Take a fresh reading: the settings decide the fields and the ticks.
    fn took(&mut self, snapshot: BuildSnapshot) {
        let limits = |s: &BuildSnapshot| {
            (
                whole(s, "searchResults", 8),
                whole(s, "searchBytes", 24_000),
            )
        };
        if self.snapshot.as_ref().map(limits) != Some(limits(&snapshot)) {
            self.limits = Some(limits(&snapshot));
        }
        let saved = excluded(&snapshot);
        if self.snapshot.as_ref().map(excluded) != Some(saved.clone()) {
            self.draft = saved;
        }
        self.snapshot = Some(snapshot);
        self.read_error = None;
    }

    /// Read the status and the folders when first drawn, and follow a build.
    fn watch(&mut self, cx: &mut Context<Agent>) {
        self.on_screen = true;
        let Some(root) = self.workspace.clone() else {
            return;
        };
        let follow = self.snapshot.is_none() && self.read_error.is_none()
            || building(self.snapshot.as_ref().and_then(|s| s.job.as_ref()));
        if self.polling || !follow {
            return;
        }
        self.polling = true;
        let need_folders = self.folders.is_none();
        cx.spawn(async move |this, cx| {
            let Ok(host) = this.update(cx, |this, cx| this.store.read(cx).host.clone()) else {
                return;
            };
            if need_folders {
                let folders = commands::index_folders(&*host, &root)
                    .await
                    .map_err(|e| format!("Could not read this project's folders: {e}"));
                let _ = this.update(cx, |this, cx| {
                    this.index.folders = Some(folders);
                    cx.notify();
                });
            }
            loop {
                let read = commands::index_status(&*host, &root).await;
                let again = this.update(cx, |this, cx| {
                    let index = &mut this.index;
                    index.on_screen = false;
                    if index.workspace.as_deref() != Some(&root) {
                        index.polling = false;
                        return false;
                    }
                    match read {
                        Ok(snapshot) => index.took(snapshot),
                        Err(e) => {
                            index.read_error = Some(format!("Could not read index status: {e}"));
                        }
                    }
                    cx.notify();
                    true
                });
                if !matches!(again, Ok(true)) {
                    return;
                }
                cx.background_executor().timer(POLL).await;
                let more = this.update(cx, |this, _| {
                    let index = &mut this.index;
                    let job = index.snapshot.as_ref().and_then(|s| s.job.as_ref());
                    index.polling = index.on_screen && building(job);
                    index.polling
                });
                if !matches!(more, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    fn perform(&mut self, act: Act, cx: &mut Context<Agent>) {
        let Some(root) = self.workspace.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        self.action_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let Ok(host) = this.update(cx, |this, cx| this.store.read(cx).host.clone()) else {
                return;
            };
            let done = async {
                match act {
                    Act::Save(settings) => {
                        commands::save_index_settings(&*host, &root, &settings).await
                    }
                    Act::SaveAndBuild(settings) => {
                        commands::save_index_settings(&*host, &root, &settings).await?;
                        commands::start_index_build(&*host, &root).await
                    }
                    Act::Build => commands::start_index_build(&*host, &root).await,
                    Act::Cancel => commands::cancel_index_build(&*host, &root).await,
                }
            }
            .await;
            let after = commands::index_status(&*host, &root).await;
            let _ = this.update(cx, |this, cx| {
                let index = &mut this.index;
                index.busy = false;
                if index.workspace.as_deref() == Some(&root) {
                    index.action_error = done.err();
                    if let Ok(snapshot) = after {
                        index.took(snapshot);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn blocks(&mut self, _: &Entity<Store>, cx: &mut Context<Agent>) -> Vec<Block> {
        self.watch(cx);
        if self.storage.is_none() {
            self.read_storage(cx);
        }
        let mut blocks = Vec::new();
        match &self.workspace {
            None => blocks.push(Block::new("Code index").tab(TAB).row(
                setting("No project open").hint("Open a project to build its code index."),
                cx,
            )),
            Some(_) => {
                blocks.push(self.project_block(cx));
                if self.snapshot.is_some() {
                    blocks.push(self.folders_block(cx));
                    blocks.push(self.limits_block(cx));
                }
            }
        }
        blocks.push(self.storage_block(cx));
        blocks
    }

}

#[cfg(test)]
mod tests {
    // By name: `super::*` would bring GPUI's own `test` macro.
    use super::{count, project_name, size};

    #[test]
    fn sizes_and_counts_read_as_today() {
        assert_eq!(size(12), "12 B");
        assert_eq!(size(2048), "2.0 KB");
        assert_eq!(size(3 * 1024 * 1024), "3.0 MB");
        assert_eq!(size(3 * 1024 * 1024 * 1024), "3.0 GB");
        assert_eq!(count(1234567), "1,234,567");
        assert_eq!(count(999), "999");
        assert_eq!(project_name("E:\\work\\demo\\"), "demo");
    }
}
