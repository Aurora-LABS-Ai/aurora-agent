//! Reading everything at start. Only a database with nothing saved is seeded
//! (`store/settings/slices/persistence.ts`).

use aurora_host::Host;
use serde_json::{json, Value};

use crate::engine;
use crate::fast;
use crate::images;
use crate::order::Categories;
use crate::presets::{self, Preset};
use crate::rows::Skipped;
use crate::selection::normalize_shortlist;
use crate::store::State;
use crate::types::{Model, Provider};
use crate::usage;

pub fn strings(settings: &Value, key: &str) -> Vec<String> {
    settings
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

/// The settings half of the state, from `get_app_settings`.
pub fn apply_settings(state: &mut State, settings: &Value) {
    let text = |key: &str| settings.get(key).and_then(Value::as_str).unwrap_or("");
    state.categories = Categories::normalize(settings.get("providerCategories").unwrap_or(&Value::Null));
    state.shortlist = normalize_shortlist(settings.get("chatModelShortlist").unwrap_or(&Value::Null));
    state.removed_providers = strings(settings, "removedProviderIds");
    state.removed_models = strings(settings, "removedPresetModelIds");
    state.thinking_enabled = settings.get("thinkingEnabled").and_then(Value::as_bool).unwrap_or(true);
    // An old "chat" mode was the chat surface before the surface had its own key.
    state.chat_surface = text("agentExecutionMode") == "chat" || text("auroraSurface") == "chat";
    // No shipped default: nothing chosen stays nothing, and nothing is sent.
    state.selected_model = text("selectedModel").to_string();
    state.images = images::normalize(settings.get("imageProviders").unwrap_or(&Value::Null));
}

/// Every saved provider as saved, shipped rows with the preset laid over them,
/// plus (in memory only) the shipped ones never saved. Saved order is kept.
fn merged_providers(presets: &[Preset], saved: Vec<Provider>) -> Vec<Provider> {
    let mut out: Vec<Provider> = saved
        .into_iter()
        .filter_map(|row| match presets.iter().find(|p| p.id == row.id) {
            Some(preset) => Some(presets::merge(preset, &row)),
            // A shipped row with no preset any more is not listed, never deleted.
            None => row.is_custom.then_some(row),
        })
        .collect();
    let mut next = out.iter().map(|p| p.sort_order).max().unwrap_or(-1);
    for preset in presets {
        if !out.iter().any(|p| p.id == preset.id) {
            next += 1;
            let mut row = preset.provider();
            row.sort_order = next;
            out.push(row);
        }
    }
    out
}

/// The preset models not among the saved ones (and not removed by the user).
fn unsaved_models(presets: &[Preset], saved: &[Model], removed: &[String]) -> Vec<Model> {
    presets
        .iter()
        .flat_map(Preset::models)
        .filter(|m| !saved.iter().any(|s| s.id == m.id) && !removed.contains(&m.id))
        .collect()
}

/// Keeps what could not be read: said in words, and its id so that no write
/// lands on it.
fn note(state: &mut State, what: &str, skipped: Vec<Skipped>) {
    for row in skipped {
        let named = if row.id.is_empty() { what.to_string() } else { format!("{what} (`{}`)", row.id) };
        state.warnings.push(format!("{named} could not be read and is left out: {}.", row.why));
        state.unreadable.push(row.id);
    }
}

/// Save what a database with nothing in it starts with.
async fn seed(
    host: &dyn Host,
    settings: &Value,
    state: &mut State,
    providers: &[Provider],
    missing: &[Model],
) -> Result<(), String> {
    for row in providers {
        engine::save_provider(host, row).await?;
    }
    for model in missing {
        engine::upsert_model(host, model).await?;
    }
    let mut seeded = strings(settings, "seededImageProviderIds");
    if images::seed(&mut state.images, &mut seeded) {
        engine::save_settings(
            host,
            vec![("imageProviders", json!(state.images)), ("seededImageProviderIds", json!(seeded))],
        )
        .await?;
    }
    Ok(())
}

/// Reads first, writes after. A database that holds providers is never written
/// to by a load; only one with nothing saved is seeded.
pub async fn load(host: &dyn Host) -> Result<State, String> {
    let catalogue = engine::presets(host).await?;
    let settings = engine::app_settings(host).await?;
    let mut state = State::default();
    apply_settings(&mut state, &settings);
    note(&mut state, "A shipped provider", catalogue.skipped);
    for why in images::unreadable(settings.get("imageProviders").unwrap_or(&Value::Null)) {
        state.warnings.push(why);
    }

    let mut shipped = presets::all(catalogue.rows);
    shipped.retain(|p| !state.removed_providers.contains(&p.id));

    let fresh = !engine::has_providers(host).await?;
    let saved = if fresh {
        Vec::new()
    } else {
        let read = engine::providers(host).await?;
        // A saved row that cannot be read is not listed from its preset either:
        // it would look unsaved, and an edit would write over it.
        shipped.retain(|p| !read.skipped.iter().any(|s| s.id == p.id));
        note(&mut state, "A saved provider", read.skipped);
        read.rows
    };
    let read = engine::models(host).await?;
    let mut models = read.rows;

    let mut providers = merged_providers(&shipped, saved);
    providers.retain(|p| !presets::RETIRED.contains(&p.id.as_str()));
    models.retain(|m| !presets::RETIRED.contains(&m.provider_id.as_str()));
    let mut missing = unsaved_models(&shipped, &models, &state.removed_models);
    missing.retain(|m| !read.skipped.iter().any(|s| s.id == m.id));
    note(&mut state, "A saved model", read.skipped);

    // Nobody pressed anything: a host that may not write (the native window's,
    // while it shares its data) still gets the list, and the refusal goes to
    // the warnings, which are logged, instead of onto the screen.
    if fresh {
        if let Err(error) = seed(host, &settings, &mut state, &providers, &missing).await {
            state.warnings.push(format!("The starting providers were not saved: {error}"));
        }
    }
    models.extend(missing);
    state.providers = providers;
    state.models = models;

    // Neither of these stops the list from showing.
    match engine::client_pref(host, usage::USAGE_KEY).await {
        Ok(text) => state.usage = text.map(|t| usage::parse(&t)).unwrap_or_default(),
        Err(error) => state.warnings.push(format!("Could not read the most used models: {error}")),
    }
    match engine::client_pref(host, fast::FAST_KEY).await {
        Ok(text) => state.fast = text.map(|t| fast::parse(&t)).unwrap_or_default(),
        Err(error) => state.warnings.push(format!("Could not read the Fast switches: {error}")),
    }
    if state.providers.iter().any(|p| p.id == "cursor") {
        // Signed out is an ordinary state, not a warning.
        state.cursor_ids = engine::cursor_model_ids(host).await.unwrap_or_default();
    }
    state.loaded = true;
    Ok(state)
}
