//! Skills: what is on disk, which are equipped for this project, and saving
//! that (today's `SkillsSettings.tsx` and the toggles in the settings store).

mod delete;
mod detail;
mod view;

use aurora_ui as ui;
use gpui_kit::*;
use serde_json::{json, Map, Value};

use crate::commands;
use crate::page::PluginsPage;

/// The most skills one project keeps equipped.
pub(crate) const MAX_EQUIPPED: usize = 10;
const EVERY_PROJECT: &str = "__global__";

#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Skill {
    pub storage_key: String,
    pub id: String,
    pub name: String,
    pub description: String,
    pub triggers: Vec<String>,
    /// workspace | global | builtin
    pub source: String,
    /// The file as it is on disk; empty when the engine did not say.
    pub path: String,
}

impl Skill {
    pub fn source_label(&self) -> &'static str {
        match self.source.as_str() {
            "workspace" => "Project",
            "global" => "Global",
            _ => "Built-in",
        }
    }

    /// The playbook file: as on disk, else from the storage key, which carries
    /// it lowercased after its source.
    pub fn file(&self) -> &str {
        if !self.path.is_empty() {
            return &self.path;
        }
        self.storage_key
            .split_once(':')
            .map_or(self.storage_key.as_str(), |(_, path)| path)
    }

    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        let words = format!(
            "{} {} {} {}",
            self.id,
            self.name,
            self.description,
            self.triggers.join(" ")
        );
        words.to_lowercase().contains(&query)
    }
}

/// The key a project's switches are kept under (the engine's `toggle_scope_key`).
pub(crate) fn scope_key(root: Option<&str>) -> String {
    match root.map(str::trim).filter(|r| !r.is_empty()) {
        None => EVERY_PROJECT.to_string(),
        Some(root) => root.replace('\\', "/").trim_end_matches('/').to_lowercase(),
    }
}

/// Everything in a `SKILL.md` after its front matter.
pub(crate) fn playbook(file: &str) -> &str {
    let text = file.trim_start_matches('\u{feff}');
    let Some(rest) = text.strip_prefix("---") else {
        return text.trim();
    };
    match rest.split_once("\n---") {
        Some((_, body)) => body.trim_start_matches('-').trim(),
        None => text.trim(),
    }
}

pub(crate) struct SkillsState {
    pub list: Vec<Skill>,
    pub loading: bool,
    pub loaded: bool,
    /// Why the list or the switches could not be read.
    pub error: Option<String>,
    /// Why the last change was not saved.
    pub notice: Option<String>,
    /// What the last delete removed.
    pub removed: Option<String>,
    /// `skillToggles`: scope → storage key → on. `None` until read, and then
    /// nothing may be written.
    pub toggles: Option<Map<String, Value>>,
    pub on: bool,
    pub saving: bool,
    pub global_path: Option<String>,
    pub query: Entity<ui::InputState>,
    /// The skill a person chose, by its key; without one, the first equipped.
    pub open: Option<String>,
    /// The chosen skill's playbook, or why it could not be read. The key says
    /// whose it is; `None` beside it while it is read.
    pub body: Option<(String, Option<Result<SharedString, String>>)>,
    /// Which skills stood under "Equipped" when the page was shown: a switch
    /// pressed does not take its row from under the pointer.
    pub placed: std::collections::HashMap<String, bool>,
    /// Which load is the newest, so a slow old one is dropped.
    asked: u64,
}

impl SkillsState {
    pub fn new(window: &mut Window, cx: &mut Context<PluginsPage>) -> Self {
        let query = cx.new(|cx| {
            ui::InputState::new(window, cx).placeholder("Search skills…")
        });
        cx.observe(&query, |_, _, cx| cx.notify()).detach();
        Self {
            list: Vec::new(),
            loading: false,
            loaded: false,
            error: None,
            notice: None,
            removed: None,
            toggles: None,
            on: true,
            saving: false,
            global_path: None,
            query,
            open: None,
            body: None,
            placed: Default::default(),
            asked: 0,
        }
    }

    pub fn equipped(&self, root: Option<&str>, key: &str) -> bool {
        self.on && self.equipped_saved(root, key)
    }

    /// Equipped, also while skills are paused.
    pub fn equipped_saved(&self, root: Option<&str>, key: &str) -> bool {
        self.toggles
            .as_ref()
            .and_then(|t| t.get(&scope_key(root)))
            .and_then(|scope| scope.get(key))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub fn equipped_count(&self, root: Option<&str>) -> usize {
        self.toggles
            .as_ref()
            .and_then(|t| t.get(&scope_key(root)))
            .and_then(Value::as_object)
            .map_or(0, |scope| {
                scope.values().filter(|v| v.as_bool() == Some(true)).count()
            })
    }

    fn take_settings(&mut self, settings: &Value) {
        self.toggles = Some(
            settings["skillToggles"]
                .as_object()
                .cloned()
                .unwrap_or_default(),
        );
        self.on = settings["skillsEnabled"].as_bool().unwrap_or(true);
    }
}

/// One change to the saved switches.
#[derive(Clone, Debug)]
enum Change {
    /// The master switch.
    All(bool),
    Equip { key: String, on: bool },
}

impl PluginsPage {
    pub(crate) fn load_skills(&mut self, cx: &mut Context<Self>) {
        self.skills.asked += 1;
        let asked = self.skills.asked;
        self.skills.loading = true;
        let host = self.host.clone();
        let root = self.skills_root.clone();
        cx.spawn(async move |this, cx| {
            let catalog = commands::skill_catalog(host.clone(), root).await;
            let settings = commands::app_settings(host.clone()).await;
            let global = commands::global_skills_path(host).await;
            this.update(cx, |this, cx| {
                let skills = &mut this.skills;
                if skills.asked != asked {
                    return;
                }
                skills.loading = false;
                skills.loaded = true;
                // Its file may have changed too.
                skills.body = None;
                skills.error = None;
                match catalog.and_then(|c| {
                    serde_json::from_value::<Vec<Skill>>(c["skills"].clone())
                        .map_err(|e| format!("The engine's answer was not understood: {e}"))
                }) {
                    Ok(list) => skills.list = list,
                    Err(error) => {
                        skills.list.clear();
                        skills.error = Some(format!("Could not read the skills: {error}"));
                    }
                }
                match settings {
                    Ok(settings) => skills.take_settings(&settings),
                    Err(error) => {
                        skills.toggles = None;
                        skills.error = Some(format!("Could not read what is equipped: {error}"));
                    }
                }
                skills.global_path = global.ok().flatten();
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn equip(&mut self, key: String, on: bool, cx: &mut Context<Self>) {
        let root = self.skills_root.clone();
        if on
            && self.skills.equipped_count(root.as_deref()) >= MAX_EQUIPPED
            && !self.skills.equipped(root.as_deref(), &key)
        {
            self.skills.notice = Some(format!(
                "Your loadout is full ({MAX_EQUIPPED}). Unequip one before adding another."
            ));
            cx.notify();
            return;
        }
        self.save_skills(Change::Equip { key, on }, cx);
    }

    pub(crate) fn switch_skills(&mut self, on: bool, cx: &mut Context<Self>) {
        self.save_skills(Change::All(on), cx);
    }

    /// Read the settings fresh, change one thing, save that one key, and read
    /// again, so the other window's changes are never written over.
    fn save_skills(&mut self, change: Change, cx: &mut Context<Self>) {
        if self.skills.saving || self.skills.toggles.is_none() {
            return;
        }
        self.skills.saving = true;
        self.skills.notice = None;
        let host = self.host.clone();
        let scope = scope_key(self.skills_root.as_deref());
        cx.spawn(async move |this, cx| {
            let done = async {
                let settings = commands::app_settings(host.clone()).await?;
                match change {
                    Change::All(on) => {
                        commands::save_setting(host.clone(), "skillsEnabled", json!(on)).await
                    }
                    Change::Equip { key, on } => {
                        let mut toggles = settings["skillToggles"]
                            .as_object()
                            .cloned()
                            .unwrap_or_default();
                        let entry = toggles.entry(scope).or_insert_with(|| json!({}));
                        if !entry.is_object() {
                            *entry = json!({});
                        }
                        entry[&key] = json!(on);
                        commands::save_setting(host.clone(), "skillToggles", Value::Object(toggles))
                            .await
                    }
                }
            }
            .await;
            let settings = commands::app_settings(host).await;
            this.update(cx, |this, cx| {
                this.skills.saving = false;
                if let Err(error) = done {
                    this.skills.notice = Some(format!("Could not save this: {error}"));
                }
                if let Ok(settings) = settings {
                    this.skills.take_settings(&settings);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}
