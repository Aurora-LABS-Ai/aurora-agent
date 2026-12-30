//! Starter rows written per project by the model picked in Preferences
//! (`useProjectStarters.ts`). Off until switched on with a model. The saved set
//! is shown at once; one is written on its own only for a project that has none,
//! after it has stayed open a moment; every later set comes from the refresh
//! button. The engine reads the project and keeps the rows.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use aurora_host::Host;
use aurora_ui as ui;
use chrono::Utc;
use gpui_kit::{Context, Window};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{app_log, guarded_host::Guarded, shell::Shell};

const PREFS: &str = "aurora-agent-window-starters";
/// How long a project must stay open before a set is written for it.
const SETTLE: Duration = Duration::from_secs(1); // theme-exempt: waiting out a flick through projects, not motion

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Row {
    pub kind: String,
    pub title: String,
    pub prompt: String,
    /// The chat this row carries on.
    pub chat_id: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct View {
    rows: Vec<Row>,
    run_id: Option<String>,
}

#[derive(Default)]
struct Project {
    rows: Vec<Row>,
    run: Option<String>,
    writing: bool,
}

#[derive(Default)]
pub struct Written {
    /// The pick while the switch is on; `None` keeps the fixed rows.
    model: Option<String>,
    projects: HashMap<String, Project>,
    /// A test's engine; else the window's.
    pub host: Option<Arc<dyn Host>>,
}

/// The icon of a written row.
pub fn icon(kind: &str) -> ui::Name {
    match kind {
        "continue" => ui::Name::Chat,
        "review" => ui::Name::Shield,
        "plan" => ui::Name::FileEdit,
        "fix" => ui::Name::Wrench,
        "tests" => ui::Name::Checklist,
        _ => ui::Name::WorkspaceTree,
    }
}

/// The saved switch and model: both, or nothing is written.
fn picked(prefs: &Value) -> Option<String> {
    let saved: Value = serde_json::from_str(prefs["values"][PREFS].as_str()?).ok()?;
    let model = saved["state"]["model"].as_str()?.trim();
    (saved["state"]["enabled"] == true && !model.is_empty()).then(|| model.to_string())
}

impl Shell {
    fn starters_host(&self) -> Option<Arc<dyn Host>> {
        self.home.written.host.clone().or_else(|| {
            let link = self.engine.link()?;
            Some(Guarded::open(link, self.options.log_commands))
        })
    }

    pub fn read_starter_settings(&mut self, cx: &mut Context<Self>) {
        let Some(host) = self.starters_host() else { return };
        cx.spawn(async move |this, cx| {
            let prefs = host.call("client_prefs_get", json!({})).await;
            let _ = this.update(cx, |this, cx| {
                let model = match prefs {
                    Ok(prefs) => picked(&prefs),
                    Err(error) => {
                        app_log::warn(&format!("the starter row switch was not read: {error}"));
                        None
                    }
                };
                if this.home.written.model != model {
                    this.home.written.model = model;
                    // Another model: its saved sets are read again.
                    this.home.written.projects.clear();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Whether written rows are on for what is shown.
    pub fn writes_starters(&self) -> bool {
        self.home.written.model.is_some() && !self.chat_surface()
    }

    /// The open project's written rows, and whether a set is being written.
    pub fn written_starters(&self) -> (&[Row], bool) {
        let project = self
            .project_root()
            .filter(|_| self.writes_starters())
            .and_then(|root| self.home.written.projects.get(&root));
        project.map_or((&[], false), |p| (p.rows.as_slice(), p.writing))
    }

    /// At home on a project: read its saved set once, and write one if it has
    /// none.
    pub fn follow_starters(&mut self, cx: &mut Context<Self>) {
        if !self.writes_starters() || !self.at_home() {
            return;
        }
        let (Some(root), Some(model), Some(host)) =
            (self.project_root(), self.home.written.model.clone(), self.starters_host())
        else {
            return;
        };
        if self.home.written.projects.contains_key(&root) {
            return;
        }
        self.home.written.projects.insert(root.clone(), Project::default());
        cx.spawn(async move |this, cx| {
            let args = json!({ "workspaceRoot": root, "model": model });
            let saved = host.call("starter_prompts_cached", args).await;
            let view: View = match saved {
                Ok(saved) => serde_json::from_value(saved).unwrap_or_default(),
                // The fixed rows stay; nothing is written over what could not
                // be read.
                Err(error) => return app_log::warn(&format!("saved starter rows were not read: {error}")),
            };
            let empty = view.rows.is_empty();
            let shown = this.update(cx, |this, cx| {
                this.take_starters(&root, view);
                cx.notify();
            });
            if shown.is_err() || !empty {
                return;
            }
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |this, cx| {
                // Left meanwhile: flicking through projects costs nothing.
                if this.project_root().as_ref() == Some(&root) && this.at_home() {
                    this.write_starters(root, cx);
                } else {
                    this.home.written.projects.remove(&root);
                }
            });
        })
        .detach();
    }

    fn take_starters(&mut self, root: &str, view: View) {
        if let Some(project) = self.home.written.projects.get_mut(root) {
            project.rows = view.rows;
            project.run = view.run_id;
        }
    }

    fn write_starters(&mut self, root: String, cx: &mut Context<Self>) {
        let (Some(model), Some(host)) = (self.home.written.model.clone(), self.starters_host()) else {
            return;
        };
        let project = self.home.written.projects.entry(root.clone()).or_default();
        if std::mem::replace(&mut project.writing, true) {
            return;
        }
        cx.notify();
        let run = format!("native-{}", Utc::now().timestamp_millis());
        cx.spawn(async move |this, cx| {
            let args = json!({ "workspaceRoot": root, "selection": model, "runId": run });
            let made = host.call("native_starters_write", args).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(project) = this.home.written.projects.get_mut(&root) {
                    project.writing = false;
                }
                match made {
                    Ok(made) => this.take_starters(&root, serde_json::from_value(made).unwrap_or_default()),
                    // The rows on screen stay; the engine logged the run.
                    Err(error) => app_log::warn(&format!("starter rows were not written: {error}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Note in the project's run log what was done with the rows.
    fn starter_outcome(&mut self, action: &'static str, index: Option<usize>, title: Option<String>, cx: &mut Context<Self>) {
        let (Some(root), Some(host)) = (self.project_root(), self.starters_host()) else {
            return;
        };
        let run = self.home.written.projects.get(&root).and_then(|p| p.run.clone());
        let outcome = json!({ "runId": run, "action": action, "rowIndex": index, "title": title });
        cx.background_executor()
            .spawn(async move {
                let args = json!({ "workspaceRoot": root, "outcome": outcome });
                if let Err(error) = host.call("starter_prompts_outcome", args).await {
                    app_log::warn(&format!("a starter row's use was not recorded: {error}"));
                }
            })
            .detach();
    }

    pub fn refresh_starters(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project_root() else { return };
        self.starter_outcome("refreshed", None, None, cx);
        self.write_starters(root, cx);
    }

    /// A row was pressed: it opens the chat it carries on, or puts its words
    /// in the box.
    pub fn pick_starter(&mut self, index: usize, row: &Row, window: &mut Window, cx: &mut Context<Self>) {
        if self.writes_starters() {
            let action = if row.chat_id.is_some() { "opened-chat" } else { "clicked" };
            self.starter_outcome(action, Some(index), Some(row.title.clone()), cx);
        }
        if let Some(chat) = row.chat_id.as_ref().filter(|id| self.rail.find(id).is_some()) {
            let chat = chat.clone();
            self.open_chat(&chat, cx);
            return;
        }
        let prompt = row.prompt.clone();
        self.composer.update(cx, |composer, cx| {
            composer.set_text(&prompt, window, cx);
            composer.focus(window, cx);
        });
    }
}

#[cfg(test)]
mod window_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_written_only_with_the_switch_on_and_a_model_picked() {
        let saved = |state: Value| json!({ "values": { PREFS: json!({ "state": state }).to_string() } });
        assert_eq!(picked(&saved(json!({ "enabled": true, "model": "a:b" }))).as_deref(), Some("a:b"));
        assert_eq!(picked(&saved(json!({ "enabled": true, "model": " " }))), None);
        assert_eq!(picked(&saved(json!({ "enabled": false, "model": "a:b" }))), None);
        assert_eq!(picked(&json!({ "values": {} })), None);
    }
}
