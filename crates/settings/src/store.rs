//! What is saved, as this window knows it, and the one queue every change goes
//! through.
//!
//! A change shows at once and is written in order. A write that fails puts the
//! old value back and keeps the reason, to be shown under the row. Only the
//! changed key is written, and a key that holds several values (or a
//! preference blob) is read fresh first, so today's window and this one never
//! write over each other's other settings.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use aurora_host::Host;
use gpui_kit::*;
use serde_json::{json, Map, Value};

use crate::commands;

/// A preference blob of today's interface (`zustand` persist).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PrefStore {
    pub key: &'static str,
    /// The version today's store writes, used only when nothing is saved yet.
    pub version: u32,
}

pub(crate) const THEME_PREFS: PrefStore = PrefStore {
    key: "aurora-agent-window-theme",
    version: 3,
};
pub(crate) const REFINE_PREFS: PrefStore = PrefStore {
    key: "aurora-agent-window-refine",
    version: 0,
};
pub(crate) const READ_ALOUD_PREFS: PrefStore = PrefStore {
    key: "aurora-agent-window-read-aloud",
    version: 0,
};
pub(crate) const TYPING_PREFS: PrefStore = PrefStore {
    key: "aurora-agent-window-typing",
    version: 0,
};
pub(crate) const STARTER_PREFS: PrefStore = PrefStore {
    key: "aurora-agent-window-starters",
    version: 0,
};

/// Where one value is saved.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Loc {
    /// An app setting.
    App(&'static str),
    /// A value inside an app setting that holds an object.
    Part(&'static str, Vec<&'static str>),
    /// A field of one of today's preference blobs.
    Pref(PrefStore, &'static str),
    /// Preferences → General → Lights: the engine owns it.
    LightsFeature,
    /// Whether one tool runs, asks or is blocked.
    Tool(&'static str),
}

impl Loc {
    /// The name a failure is filed under.
    pub fn id(&self) -> String {
        match self {
            Loc::App(key) => (*key).to_string(),
            Loc::Part(key, path) => format!("{key}.{}", path.join(".")),
            Loc::Pref(store, field) => format!("{}/{field}", store.key),
            Loc::LightsFeature => "lights-feature".to_string(),
            Loc::Tool(name) => format!("tool/{name}"),
        }
    }
}

#[derive(Clone, Debug)]
struct Write {
    loc: Loc,
    value: Value,
    old: Value,
}

struct Job(Vec<Write>);

impl Job {
    fn same_places(&self, other: &Job) -> bool {
        self.0.len() == other.0.len() && self.0.iter().zip(&other.0).all(|(a, b)| a.loc == b.loc)
    }
}

/// Why a preference cannot be changed from here yet.
pub(crate) const NOT_SEEDED: &str =
    "Open Aurora once first: it still keeps these choices in its own window.";

pub(crate) struct Store {
    pub host: Arc<dyn Host>,
    app: Option<Map<String, Value>>,
    prefs: Option<commands::ClientPrefs>,
    lights: Option<bool>,
    tools: Option<BTreeMap<String, String>>,
    providers: Vec<aurora_models::Provider>,
    models: Vec<aurora_models::Model>,
    /// Why something could not be read, by what it was.
    pub load_errors: BTreeMap<&'static str, String>,
    failures: HashMap<String, String>,
    queue: async_channel::Sender<Job>,
    _writer: Task<()>,
}

impl Store {
    pub fn new(host: Arc<dyn Host>, cx: &mut Context<Self>) -> Self {
        let (queue, jobs) = async_channel::unbounded::<Job>();
        let writer_host = host.clone();
        let writer = cx.spawn(async move |this, cx| {
            let mut held: Option<Job> = None;
            loop {
                let mut job = match held.take() {
                    Some(job) => job,
                    None => match jobs.recv().await {
                        Ok(job) => job,
                        Err(_) => return,
                    },
                };
                // Typing queues a write per key press: keep the newest only.
                while let Ok(mut next) = jobs.try_recv() {
                    if job.same_places(&next) {
                        for (later, earlier) in next.0.iter_mut().zip(&job.0) {
                            later.old = earlier.old.clone();
                        }
                        job = next;
                    } else {
                        held = Some(next);
                        break;
                    }
                }
                let result = write(&*writer_host, &job).await;
                if this
                    .update(cx, |this: &mut Store, cx| this.written(job, result, cx))
                    .is_err()
                {
                    return;
                }
            }
        });
        let mut store = Self {
            host,
            app: None,
            prefs: None,
            lights: None,
            tools: None,
            providers: Vec::new(),
            models: Vec::new(),
            load_errors: BTreeMap::new(),
            failures: HashMap::new(),
            queue,
            _writer: writer,
        };
        store.reload(cx);
        store
    }

    /// Read everything again.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let host = self.host.clone();
        cx.spawn(async move |this, cx| {
            let app = commands::app_settings(&*host).await;
            let prefs = commands::client_prefs(&*host).await;
            let lights = commands::lights_feature(&*host).await;
            let providers = commands::providers(&*host).await;
            let models = commands::models(&*host).await;
            let tools = commands::tool_settings(&*host).await;
            let _ = this.update(cx, |this: &mut Store, cx| {
                this.load_errors.clear();
                match app {
                    Ok(app) => this.app = Some(app),
                    Err(e) => {
                        this.load_errors.insert("settings", e);
                    }
                }
                match prefs {
                    Ok(prefs) => this.prefs = Some(prefs),
                    Err(e) => {
                        this.load_errors.insert("preferences", e);
                    }
                }
                match lights {
                    Ok(on) => this.lights = Some(on),
                    Err(e) => {
                        this.load_errors.insert("lights", e);
                    }
                }
                match tools {
                    Ok(tools) => this.tools = Some(tools),
                    Err(e) => {
                        this.load_errors.insert("tool approvals", e);
                    }
                }
                match (providers, models) {
                    (Ok(providers), Ok(models)) => {
                        this.providers = providers;
                        this.models = models;
                    }
                    (Err(e), _) | (_, Err(e)) => {
                        this.load_errors.insert("models", e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The app settings have been read.
    pub fn loaded(&self) -> bool {
        self.app.is_some()
    }

    /// Every app setting as read, for what is built from several of them.
    pub fn app(&self) -> Option<&Map<String, Value>> {
        self.app.as_ref()
    }

    pub fn prefs_loaded(&self) -> bool {
        self.prefs.is_some()
    }

    /// Why today's preference blobs cannot be written from here, if they cannot.
    pub fn prefs_locked(&self) -> Option<&'static str> {
        match &self.prefs {
            Some(prefs) if !prefs.seeded => Some(NOT_SEEDED),
            _ => None,
        }
    }

    pub fn tools_loaded(&self) -> bool {
        self.tools.is_some()
    }

    pub fn lights_feature(&self) -> Option<bool> {
        self.lights
    }

    pub fn providers(&self) -> &[aurora_models::Provider] {
        &self.providers
    }

    pub fn models(&self) -> &[aurora_models::Model] {
        &self.models
    }

    // ── Reading ──

    fn blob(&self, store: PrefStore) -> Option<Value> {
        let text = self.prefs.as_ref()?.values.get(store.key)?;
        serde_json::from_str(text).ok()
    }

    /// The saved value, or `Null` when nothing is saved.
    pub fn get(&self, loc: &Loc) -> Value {
        let value = match loc {
            Loc::App(key) => self.app.as_ref().and_then(|app| app.get(*key)).cloned(),
            Loc::Part(key, path) => self.app.as_ref().and_then(|app| {
                path.iter()
                    .try_fold(app.get(*key)?, |at, step| at.get(*step))
                    .cloned()
            }),
            Loc::Pref(store, field) => self
                .blob(*store)
                .and_then(|blob| blob.get("state")?.get(*field).cloned()),
            Loc::LightsFeature => self.lights.map(Value::Bool),
            Loc::Tool(name) => self
                .tools
                .as_ref()
                .and_then(|tools| tools.get(*name))
                .map(|mode| Value::String(mode.clone())),
        };
        value.unwrap_or(Value::Null)
    }

    pub fn flag(&self, loc: &Loc, default: bool) -> bool {
        self.get(loc).as_bool().unwrap_or(default)
    }

    pub fn text(&self, loc: &Loc) -> String {
        self.get(loc).as_str().unwrap_or_default().to_string()
    }

    pub fn number(&self, loc: &Loc, default: f64) -> f64 {
        self.get(loc).as_f64().unwrap_or(default)
    }

    /// Why the last write to any of these failed.
    pub fn failure(&self, locs: &[Loc]) -> Option<String> {
        locs.iter()
            .find_map(|loc| self.failures.get(&loc.id()).cloned())
    }

    // ── Writing ──

    pub fn set(&mut self, loc: Loc, value: Value, cx: &mut Context<Self>) {
        self.set_all(vec![(loc, value)], cx);
    }

    /// Several values that belong together (a setting and its older mirror).
    pub fn set_all(&mut self, changes: Vec<(Loc, Value)>, cx: &mut Context<Self>) {
        let mut writes = Vec::new();
        for (loc, value) in changes {
            // Nothing is written over what has not been read.
            let ready = match &loc {
                Loc::App(_) | Loc::Part(..) => self.app.is_some(),
                Loc::Pref(..) => self.prefs.as_ref().is_some_and(|p| p.seeded),
                Loc::LightsFeature => self.lights.is_some(),
                Loc::Tool(_) => self.tools.is_some(),
            };
            let old = self.get(&loc);
            if !ready || old == value {
                continue;
            }
            self.failures.remove(&loc.id());
            self.put(&loc, value.clone());
            writes.push(Write { loc, value, old });
        }
        if !writes.is_empty() {
            // The writer lives as long as the store, so this cannot fail.
            let _ = self.queue.try_send(Job(writes));
            cx.notify();
        }
    }

    /// Change the copy held here.
    fn put(&mut self, loc: &Loc, value: Value) {
        match loc {
            Loc::App(key) => {
                if let Some(app) = &mut self.app {
                    app.insert((*key).to_string(), value);
                }
            }
            Loc::Part(key, path) => {
                if let Some(app) = &mut self.app {
                    let root = app.entry((*key).to_string()).or_insert(Value::Null);
                    put_at(root, path, value);
                }
            }
            Loc::Pref(store, field) => {
                let mut blob = self.blob(*store).unwrap_or_else(|| empty_blob(*store));
                put_at(&mut blob, &["state", field], value);
                if let Some(prefs) = &mut self.prefs {
                    prefs.values.insert(store.key.to_string(), blob.to_string());
                }
            }
            Loc::LightsFeature => self.lights = value.as_bool(),
            Loc::Tool(name) => {
                if let Some(tools) = &mut self.tools {
                    match value.as_str() {
                        Some(mode) => tools.insert((*name).to_string(), mode.to_string()),
                        // Never set before: back to that.
                        None => tools.remove(*name),
                    };
                }
            }
        }
    }

    fn written(&mut self, job: Job, result: Result<(), String>, cx: &mut Context<Self>) {
        for write in job.0 {
            match &result {
                Ok(()) => {
                    self.failures.remove(&write.loc.id());
                }
                Err(reason) => {
                    // A newer change made meanwhile is left alone.
                    if self.get(&write.loc) == write.value {
                        self.put(&write.loc, write.old);
                    }
                    self.failures
                        .insert(write.loc.id(), format!("Could not save this: {reason}"));
                }
            }
        }
        cx.notify();
    }
}

fn empty_blob(store: PrefStore) -> Value {
    json!({ "state": {}, "version": store.version })
}

/// Set a value inside an object, making the objects on the way.
fn put_at(root: &mut Value, path: &[&str], value: Value) {
    let Some((step, rest)) = path.split_first() else {
        *root = value;
        return;
    };
    if !root.is_object() {
        *root = json!({});
    }
    if let Some(object) = root.as_object_mut() {
        put_at(
            object.entry((*step).to_string()).or_insert(Value::Null),
            rest,
            value,
        );
    }
}

async fn write(host: &dyn Host, job: &Job) -> Result<(), String> {
    let mut entries: Vec<(String, Value)> = Vec::new();
    // An object setting is read once, then every change to it applied.
    let mut fresh: Option<Map<String, Value>> = None;
    for change in &job.0 {
        match &change.loc {
            Loc::App(key) => entries.push(((*key).to_string(), change.value.clone())),
            Loc::Part(key, path) => {
                if fresh.is_none() {
                    fresh = Some(commands::app_settings(host).await?);
                }
                let at = match entries.iter().position(|(k, _)| k == key) {
                    Some(at) => at,
                    None => {
                        let saved = fresh.as_ref().and_then(|app| app.get(*key)).cloned();
                        entries.push(((*key).to_string(), saved.unwrap_or(Value::Null)));
                        entries.len() - 1
                    }
                };
                put_at(&mut entries[at].1, path, change.value.clone());
            }
            Loc::Pref(store, field) => {
                let prefs = commands::client_prefs(host).await?;
                if !prefs.seeded {
                    return Err(NOT_SEEDED.to_string());
                }
                let mut blob = match prefs.values.get(store.key) {
                    Some(text) => serde_json::from_str(text).map_err(|error| {
                        format!("the saved preferences could not be read ({error}), so they were not changed")
                    })?,
                    None => empty_blob(*store),
                };
                put_at(&mut blob, &["state", field], change.value.clone());
                commands::save_client_pref(host, store.key, blob.to_string()).await?;
            }
            Loc::LightsFeature => {
                let wanted = change.value.as_bool().unwrap_or(false);
                let now = commands::set_lights_feature(host, wanted).await?;
                if now != wanted {
                    return Err("the engine kept the old choice".to_string());
                }
            }
            Loc::Tool(name) => {
                let mode = change.value.as_str().unwrap_or("always_ask");
                commands::set_tool_approval(host, name, mode).await?;
            }
        }
    }
    if entries.is_empty() {
        return Ok(());
    }
    commands::save_app_settings(host, entries).await
}
