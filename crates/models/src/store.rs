//! The one owner of providers, models and the picked model.
//!
//! Today's window can be open beside this one on the same settings, so every
//! write reads the record again, changes only what the user changed, and
//! writes that record or key alone.

use std::sync::{Arc, Mutex, MutexGuard};

use aurora_host::Host;
use serde_json::{json, Value};

use crate::engine;
use crate::images::ImageProvider;
use crate::load::{self, strings};
use crate::order::Categories;
use crate::picker::{self, PickerModel};
use crate::reasoning;
use crate::selection::{self, SHORTLIST_MAX};
use crate::types::{split_selection, Model, NotReady, Provider};
use crate::usage::{self, UsageMap};

/// What moved, so a view redraws only for what it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The first load, or a reload.
    Loaded,
    Providers,
    Models,
    Images,
    /// The picked model or the shortlist.
    Selection,
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub loaded: bool,
    pub providers: Vec<Provider>,
    pub models: Vec<Model>,
    pub images: Vec<ImageProvider>,
    pub categories: Categories,
    pub selected_model: String,
    pub shortlist: Vec<String>,
    pub thinking_enabled: bool,
    pub chat_surface: bool,
    pub removed_providers: Vec<String>,
    pub removed_models: Vec<String>,
    pub usage: UsageMap,
    /// Model row ids with the Fast switch on.
    pub fast: std::collections::BTreeMap<String, bool>,
    /// Every model id Cursor offers, for the Fast switch.
    pub cursor_ids: Vec<String>,
    /// Things that failed without stopping the load, in words.
    pub warnings: Vec<String>,
    /// Ids of the saved rows that could not be read. Nothing writes over them.
    pub unreadable: Vec<String>,
}

impl State {
    pub fn provider(&self, id: &str) -> Option<&Provider> {
        self.providers.iter().find(|p| p.id == id)
    }

    /// A provider's rows in their saved order.
    pub fn models_of<'a>(&'a self, provider_id: &str) -> Vec<&'a Model> {
        let mut own: Vec<&Model> = self.models.iter().filter(|m| m.provider_id == provider_id).collect();
        own.sort_by_key(|m| m.sort_order);
        own
    }

    /// Why the picked model is not in the picker, for its trigger to say.
    pub fn why_not_ready(&self, pick: &str) -> Option<NotReady> {
        let provider = split_selection(pick).and_then(|(id, _)| self.provider(id));
        match provider {
            Some(provider) => provider.not_ready(),
            None => Some(NotReady::NoProvider),
        }
    }

    pub fn model_for(&self, pick: &str) -> Option<&Model> {
        let (provider, key) = split_selection(pick)?;
        self.models.iter().find(|m| m.provider_id == provider && m.model_key == key)
    }

    /// The model a chat shows and sends with (`pinned` is the chat's own pick).
    pub fn chat_model(&self, pinned: Option<&str>, chat_surface: bool) -> String {
        selection::resolve(pinned, &self.selected_model, chat_surface, &self.shortlist, &self.models)
    }

    /// Picker rows: Aurora Chat offers its shortlist and picture models.
    pub fn picker_models(&self, chat_surface: bool) -> Vec<PickerModel> {
        let mut rows = picker::language_models(&self.providers, &self.models);
        if chat_surface && !self.shortlist.is_empty() {
            rows.retain(|r| self.shortlist.contains(&r.selection()));
        }
        if chat_surface {
            rows.extend(picker::picture_models(&self.images));
        }
        rows
    }

    /// The most used picks among `rows`, the current one left out.
    pub fn most_used(&self, rows: &[PickerModel], current: &str, now_ms: i64, limit: usize) -> Vec<String> {
        let keys: Vec<String> = rows.iter().map(PickerModel::selection).filter(|k| k != current).collect();
        usage::rank(keys.iter().map(String::as_str), &self.usage, now_ms, limit)
    }

    fn first_model_after(&self, gone_provider: &str) -> String {
        let mut rest: Vec<&Model> = self.models.iter().filter(|m| m.enabled).collect();
        rest.sort_by_key(|m| (m.provider_id != gone_provider, m.sort_order));
        rest.first().map(|m| m.selection()).unwrap_or_default()
    }

    /// Why nothing may be sent with `pick`, in words; `None` when it may. The
    /// button and the engine link both ask this, so neither can be more lax.
    pub fn send_problem(&self, pick: &str) -> Option<&'static str> {
        let Some((provider, _)) = split_selection(pick) else {
            return Some("Choose a model before sending.");
        };
        let listed = self.picker_models(false).iter().any(|row| row.selection() == pick);
        match self.provider(provider).map(Provider::not_ready) {
            Some(Some(NotReady::Disabled)) => Some("This model's provider is switched off."),
            Some(Some(NotReady::NoKey)) => Some("This model's provider has no key."),
            Some(None) if listed && self.model_for(pick).is_none_or(|m| m.enabled) => None,
            _ => Some("This model is not set up. Choose another one."),
        }
    }
}

pub struct Models {
    pub(crate) host: Arc<dyn Host>,
    state: Mutex<State>,
    listeners: Mutex<Vec<async_channel::Sender<Change>>>,
    /// Chat id → the model picked for it before its first message. Kept
    /// outside `state`, which a reload replaces.
    drafts: Mutex<std::collections::HashMap<String, String>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Models {
    pub fn new(host: Arc<dyn Host>) -> Arc<Self> {
        Arc::new(Self {
            host,
            state: Mutex::default(),
            listeners: Mutex::default(),
            drafts: Mutex::default(),
        })
    }

    pub fn host(&self) -> Arc<dyn Host> {
        self.host.clone()
    }

    /// Read the state. Keep nothing across a change: ask again.
    pub fn read<T>(&self, read: impl FnOnce(&State) -> T) -> T {
        read(&locked(&self.state))
    }

    /// Every later change.
    pub fn subscribe(&self) -> async_channel::Receiver<Change> {
        let (send, receive) = async_channel::unbounded();
        locked(&self.listeners).push(send);
        receive
    }

    pub(crate) fn update(&self, change: Change, write: impl FnOnce(&mut State)) {
        write(&mut locked(&self.state));
        locked(&self.listeners).retain(|l| l.try_send(change).is_ok());
    }

    /// Reads everything. Safe to call again: a reload.
    pub async fn load(&self) -> Result<(), String> {
        let loaded = load::load(&*self.host).await?;
        self.update(Change::Loaded, |state| *state = loaded);
        Ok(())
    }

    /// Reads one setting fresh, applies the change, and writes that key if it
    /// differs.
    pub(crate) async fn change_setting(
        &self,
        key: &str,
        change: impl FnOnce(&Value) -> Value,
    ) -> Result<Value, String> {
        let settings = engine::app_settings(&*self.host).await?;
        let before = settings.get(key).cloned().unwrap_or(Value::Null);
        let after = change(&before);
        if after != before {
            engine::save_settings(&*self.host, vec![(key, after.clone())]).await?;
        }
        Ok(after)
    }

    // ── Providers ──────────────────────────────────────────────────────────

    /// Change one provider on top of what is saved now.
    pub async fn edit_provider(&self, id: &str, edit: impl Fn(&mut Provider)) -> Result<(), String> {
        let mut shown = self.read(|s| s.provider(id).cloned()).ok_or_else(|| format!("No provider `{id}`"))?;
        // The saved row as it is now, so nothing but this edit is written. A
        // shipped provider never saved yet is written from what is shown.
        let mut row = engine::provider(&*self.host, id).await?.unwrap_or_else(|| shown.clone());
        for target in [&mut row, &mut shown] {
            edit(target);
            tidy(target);
        }
        engine::save_provider(&*self.host, &row).await?;
        self.update(Change::Providers, |s| {
            if let Some(slot) = s.providers.iter_mut().find(|p| p.id == id) {
                *slot = shown;
            }
        });
        Ok(())
    }

    /// Adds the user's own provider and returns its id.
    pub async fn add_custom_provider(&self, mut row: Provider) -> Result<String, String> {
        row.id = uuid::Uuid::new_v4().to_string();
        row.is_custom = true;
        row.sort_order = self.read(|s| s.providers.len() as i32);
        engine::save_provider(&*self.host, &row).await?;
        let id = row.id.clone();
        let seed = (!row.model.trim().is_empty()).then(|| Model::new(&id, row.model.trim()));
        if let Some(model) = &seed {
            if let Err(error) = engine::upsert_model(&*self.host, model).await {
                // A provider without its model is half of what was asked.
                let back = engine::delete_provider(&*self.host, &row.id).await;
                return Err(undone(error, back));
            }
        }
        self.update(Change::Providers, |s| {
            s.providers.push(row);
            s.models.extend(seed);
        });
        Ok(id)
    }

    /// Deletes a custom provider, or takes a shipped one off the list for good.
    pub async fn remove_provider(&self, id: &str) -> Result<(), String> {
        let row = self.read(|s| s.provider(id).cloned()).ok_or_else(|| format!("No provider `{id}`"))?;
        if !row.is_custom {
            let removed = self
                .change_setting("removedProviderIds", |v| add_text(v, id))
                .await?;
            self.update(Change::Providers, |s| s.removed_providers = strings(&json!({"v": removed}), "v"));
        }
        if let Err(error) = engine::delete_provider(&*self.host, id).await {
            if !row.is_custom {
                let back = self.change_setting("removedProviderIds", |v| drop_text(v, id)).await;
                let back = back.map(|_| ());
                self.update(Change::Providers, |s| s.removed_providers.retain(|r| r != id));
                return Err(undone(error, back));
            }
            return Err(error);
        }
        let was_selected = self.read(|s| split_selection(&s.selected_model).is_some_and(|(p, _)| p == id));
        self.update(Change::Providers, |s| {
            s.providers.retain(|p| p.id != id);
            s.models.retain(|m| m.provider_id != id);
        });
        if was_selected {
            self.set_selected_model("").await?;
        }
        Ok(())
    }

    // ── Models ─────────────────────────────────────────────────────────────

    pub async fn edit_model(&self, id: &str, edit: impl FnOnce(&mut Model)) -> Result<(), String> {
        let local = self
            .read(|s| s.models.iter().find(|m| m.id == id).cloned())
            .ok_or_else(|| format!("No model `{id}`"))?;
        let saved = engine::models_for(&*self.host, &local.provider_id).await?;
        if let Some(bad) = saved.skipped.iter().find(|s| s.id == id) {
            return Err(format!("The saved model could not be read, so it was not changed: {}.", bad.why));
        }
        let mut row = saved.rows.into_iter().find(|m| m.id == id).unwrap_or(local);
        edit(&mut row);
        engine::upsert_model(&*self.host, &row).await?;
        self.update(Change::Models, |s| {
            if let Some(slot) = s.models.iter_mut().find(|m| m.id == id) {
                *slot = row;
            }
        });
        Ok(())
    }

    /// Fills blanks from the public model list. Only a row already saved is
    /// written; one listed from a preset but never saved is left alone.
    pub async fn fill_model(&self, id: &str, edit: impl FnOnce(&mut Model)) -> Result<(), String> {
        let Some(provider) = self.read(|s| s.models.iter().find(|m| m.id == id).map(|m| m.provider_id.clone())) else {
            return Ok(());
        };
        let saved = engine::models_for(&*self.host, &provider).await?;
        if saved.rows.iter().any(|m| m.id == id) {
            self.edit_model(id, edit).await?;
        }
        Ok(())
    }

    /// Adds (or replaces) one row at the end of its provider.
    pub async fn add_model(&self, mut model: Model) -> Result<String, String> {
        model.id = format!("{}::{}", model.provider_id, model.model_key);
        model.sort_order = self.read(|s| {
            s.models_of(&model.provider_id).iter().filter(|m| m.id != model.id).count() as i32
        });
        engine::upsert_model(&*self.host, &model).await?;
        let id = model.id.clone();
        if self.read(|s| s.removed_models.contains(&id)) {
            if let Err(error) = self.change_setting("removedPresetModelIds", |v| drop_text(v, &id)).await {
                // Still marked removed, it would vanish at the next start.
                let back = engine::delete_model(&*self.host, &model.provider_id, &model.model_key).await;
                return Err(undone(error, back));
            }
        }
        self.update(Change::Models, |s| {
            s.removed_models.retain(|r| r != &model.id);
            s.models.retain(|m| m.id != model.id);
            s.models.push(model);
        });
        Ok(id)
    }

    pub async fn delete_model(&self, id: &str) -> Result<(), String> {
        let row = self
            .read(|s| s.models.iter().find(|m| m.id == id).cloned())
            .ok_or_else(|| format!("No model `{id}`"))?;
        engine::delete_model(&*self.host, &row.provider_id, &row.model_key).await?;
        // A shipped row's model must not come back at the next start.
        let shipped = self.read(|s| s.provider(&row.provider_id).is_some_and(|p| !p.is_custom));
        if shipped {
            if let Err(error) = self.change_setting("removedPresetModelIds", |v| add_text(v, id)).await {
                // Unmarked, it would come back anyway: put the row back now.
                let back = engine::upsert_model(&*self.host, &row).await;
                return Err(undone(error, back));
            }
        }
        let was_selected = self.read(|s| s.selected_model == row.selection());
        self.update(Change::Models, |s| {
            s.models.retain(|m| m.id != id);
            if shipped && !s.removed_models.iter().any(|r| r == id) {
                s.removed_models.push(id.to_string());
            }
        });
        if was_selected {
            let next = self.read(|s| s.first_model_after(&row.provider_id));
            self.set_selected_model(&next).await?;
        }
        Ok(())
    }

    /// A provider's whole list, from its account or endpoint list. `renames`
    /// maps old model ids to new ones, so the picked model follows.
    pub async fn replace_models(
        &self,
        provider_id: &str,
        mut rows: Vec<Model>,
        renames: &std::collections::HashMap<String, String>,
    ) -> Result<(), String> {
        // Replacing the list would delete a row this build cannot read.
        let own = format!("{provider_id}::");
        if self.read(|s| s.unreadable.iter().any(|id| id.starts_with(&own))) {
            return Err("One of this provider's saved models could not be read, so its list was not replaced.".into());
        }
        for (index, row) in rows.iter_mut().enumerate() {
            row.provider_id = provider_id.to_string();
            row.id = format!("{provider_id}::{}", row.model_key);
            row.sort_order = index as i32;
        }
        engine::replace_models(&*self.host, provider_id, &rows).await?;
        let picked = self.read(|s| s.selected_model.clone());
        let next = split_selection(&picked)
            .filter(|(p, _)| *p == provider_id)
            .and_then(|(_, key)| {
                let key = renames.get(key).map_or(key, String::as_str);
                if rows.iter().any(|m| m.model_key == key) {
                    Some(format!("{provider_id}:{key}"))
                } else {
                    rows.first().map(Model::selection)
                }
            })
            .filter(|next| *next != picked);
        self.update(Change::Models, |s| {
            s.models.retain(|m| m.provider_id != provider_id);
            s.models.extend(rows);
        });
        if let Some(next) = next {
            self.set_selected_model(&next).await?;
        }
        Ok(())
    }

    // ── The picked model ───────────────────────────────────────────────────

    /// The model new chats start on.
    pub async fn set_selected_model(&self, pick: &str) -> Result<(), String> {
        let thinking = self.read(|s| {
            s.model_for(pick).map_or(s.thinking_enabled, |model| {
                reasoning::thinking_for_selection(model, &s.models_of(&model.provider_id), s.thinking_enabled)
            })
        });
        engine::save_settings(
            &*self.host,
            vec![("selectedModel", json!(pick)), ("thinkingEnabled", json!(thinking))],
        )
        .await?;
        self.update(Change::Selection, |s| {
            s.selected_model = pick.to_string();
            s.thinking_enabled = thinking;
        });
        Ok(())
    }

    /// Pins a model to one chat. A chat that has sent nothing is not on disk
    /// yet: its pick is held here until the first message writes it.
    pub async fn set_chat_model(&self, thread_id: &str, pick: &str) -> Result<(), String> {
        match engine::set_thread_model(&*self.host, thread_id, pick).await {
            Ok(()) => {
                locked(&self.drafts).remove(thread_id);
                Ok(())
            }
            Err(error) if error.contains("does not exist") => {
                locked(&self.drafts).insert(thread_id.to_string(), pick.to_string());
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    /// What was picked for a chat that is not on disk yet.
    pub fn draft_model(&self, thread_id: &str) -> Option<String> {
        locked(&self.drafts).get(thread_id).cloned()
    }

    /// Counts a pick towards "Most used".
    pub async fn record_use(&self, pick: &str, now_ms: i64) -> Result<(), String> {
        let stored = engine::client_pref(&*self.host, usage::USAGE_KEY).await?;
        let mut map = stored.map(|t| usage::parse(&t)).unwrap_or_default();
        usage::bump(&mut map, pick, now_ms);
        let text = serde_json::to_string(&map).map_err(|e| e.to_string())?;
        engine::save_client_pref(&*self.host, usage::USAGE_KEY, &text).await?;
        self.update(Change::Selection, |s| s.usage = map);
        Ok(())
    }

    /// Puts a model on or off Aurora Chat's shortlist; a full list refuses.
    pub async fn toggle_shortlist(&self, pick: &str) -> Result<(), String> {
        let stored = self
            .change_setting("chatModelShortlist", |v| {
                let mut list = selection::normalize_shortlist(v);
                if list.iter().any(|e| e == pick) {
                    list.retain(|e| e != pick);
                } else if list.len() < SHORTLIST_MAX {
                    list.push(pick.to_string());
                }
                json!(list)
            })
            .await?;
        self.update(Change::Selection, |s| s.shortlist = selection::normalize_shortlist(&stored));
        Ok(())
    }

    // ── Categories and picture providers ───────────────────────────────────

    pub async fn edit_categories(&self, edit: impl FnOnce(&mut Categories)) -> Result<(), String> {
        let stored = self
            .change_setting("providerCategories", |v| {
                let mut categories = Categories::normalize(v);
                edit(&mut categories);
                json!(categories)
            })
            .await?;
        self.update(Change::Providers, |s| s.categories = Categories::normalize(&stored));
        Ok(())
    }

    /// Change the picture providers on top of what is saved now.
    pub async fn edit_images(&self, edit: impl FnOnce(&mut Vec<ImageProvider>)) -> Result<(), String> {
        let stored = self
            .change_setting("imageProviders", |v| {
                let mut rows = crate::images::normalize(v);
                edit(&mut rows);
                json!(rows)
            })
            .await?;
        self.update(Change::Images, |s| s.images = crate::images::normalize(&stored));
        Ok(())
    }
}

fn tidy(row: &mut Provider) {
    row.nickname = row.nickname.take().map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    row.description = row.description.as_deref().and_then(description);
    row.api_keys = row
        .api_keys
        .take()
        .map(|keys| keys.into_iter().filter(|k| !k.trim().is_empty()).collect::<Vec<_>>())
        .filter(|keys| !keys.is_empty());
}

/// One line, at most 150 characters.
pub fn description(value: &str) -> Option<String> {
    let line = value.split_whitespace().collect::<Vec<_>>().join(" ");
    let line: String = line.chars().take(150).collect();
    Some(line).filter(|l| !l.is_empty())
}

/// A change of two writes whose second failed: what to say, after trying to
/// take the first one back.
fn undone(error: String, back: Result<(), String>) -> String {
    match back {
        Ok(()) => format!("Nothing was changed: {error}"),
        Err(also) => format!("Only part of the change was saved ({error}), and it could not be undone: {also}"),
    }
}

fn add_text(list: &Value, item: &str) -> Value {
    let mut out = strings(&json!({ "v": list }), "v");
    if !out.iter().any(|e| e == item) {
        out.push(item.to_string());
    }
    json!(out)
}

fn drop_text(list: &Value, item: &str) -> Value {
    let mut out = strings(&json!({ "v": list }), "v");
    out.retain(|e| e != item);
    json!(out)
}
