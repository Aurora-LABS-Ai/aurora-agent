//! The two things the composer asks of a chat besides a turn, for a host that
//! does not build requests itself: `/compact` and `/suggest`. Each builds the
//! provider settings the way a turn does ([`super::engine_turn`]) and sends one
//! request to a model. Everything that can refuse is checked first, so a
//! refusal leaves the conversation as it was.

use std::sync::Arc;

use serde_json::Value;

use super::engine_turn::{build_request, find_thread, plan_turn, SavedWindowPrefs};
use super::{resolve_engine_model, AgentRegistry, EngineTurn, EventEmitter, TurnDriver};
use crate::agent_runtime::turn_build::provider::values::TurnValues;
use crate::agent_runtime::turn_build::provider::{EngineModelFacts, ResolvedTurnModel};

/// The window's composer preferences, where the quick-reply model is kept.
const REFINE_PREF_KEY: &str = "aurora-agent-window-refine";

/// The model `selection` names, or a refusal: a fallback to another model
/// would spend money the person did not choose to spend.
async fn exactly(
    registry: &Arc<AgentRegistry>,
    selection: &str,
    facts: EngineModelFacts,
) -> Result<ResolvedTurnModel, String> {
    let provider = selection.split_once(':').map(|(provider, _)| provider);
    resolve_engine_model(registry, selection.to_string(), facts)
        .await?
        .filter(|found| Some(found.provider_id.as_str()) == provider)
        .ok_or_else(|| format!("{selection} is not a model that is set up here"))
}

/// Summarise the chat's earlier messages now. `turn.message` is not used.
/// `Ok(None)`: there was nothing to summarise. The usual `compaction_*`
/// events go out on `emitter` under `turn.turn_id`.
pub async fn engine_compact<E: EventEmitter>(
    registry: Arc<AgentRegistry>,
    emitter: Arc<E>,
    turn: EngineTurn,
) -> Result<Option<(u32, u32)>, String> {
    let lookup_registry = registry.clone();
    let lookup = turn.clone();
    let found = tokio::task::spawn_blocking(move || {
        let Some(existing) = find_thread(&lookup_registry, &lookup.thread_id)
            .map_err(|e| e.to_string())?
        else {
            // A chat never written has nothing to summarise, and asking must
            // not create it.
            return Ok::<_, String>(None);
        };
        let settings = lookup_registry.app_settings();
        let prefs = SavedWindowPrefs::load(&lookup_registry);
        let plan = plan_turn(&lookup, Some(&existing), &settings)?;
        Ok(Some((settings, prefs, plan)))
    })
    .await
    .map_err(|e| format!("the summary could not be set up: {e}"))??;
    let Some((settings, prefs, plan)) = found else {
        return Ok(None);
    };
    let facts = EngineModelFacts {
        saved_fast: Some(Arc::new(prefs.fast.clone())),
        values: turn.values.clone(),
        ..EngineModelFacts::default()
    };
    let model = exactly(&registry, &plan.selection, facts).await?;
    let request = build_request(&turn, &plan, &settings, &prefs, model);
    TurnDriver::new(registry, emitter)
        .compact_thread(request)
        .await
        .map_err(|e| e.to_string())
}

/// The composer's saved quick-reply model, when one is picked.
fn quick_reply_model(registry: &AgentRegistry) -> Option<String> {
    let db = registry.settings_source()?;
    let mut saved = None;
    db.with_db(&mut |db| match db.settings().client_prefs() {
        Ok(prefs) => saved = prefs.values.get(REFINE_PREF_KEY).cloned(),
        Err(error) => crate::logging::log_warn(
            "agent_v2",
            &format!("could not read the saved quick-reply model: {error}"),
        ),
    });
    let pick = serde_json::from_str::<Value>(&saved?).ok()?["state"]["replySuggestModel"]
        .as_str()?
        .trim()
        .to_string();
    (!pick.is_empty()).then_some(pick)
}

/// Quick replies to the chat's last answer, written by Settings' quick-reply
/// model, else by `model`. The run is logged under `run_id`.
pub async fn engine_suggest(
    registry: Arc<AgentRegistry>,
    thread_id: String,
    model: String,
    run_id: String,
) -> Result<Vec<String>, String> {
    engine_suggest_with(registry, thread_id, model, run_id, TurnValues::default()).await
}

/// [`engine_suggest`] with the values chosen for the chat's model, used when
/// the replies are written by that model and not by a quick-reply one.
pub async fn engine_suggest_with(
    registry: Arc<AgentRegistry>,
    thread_id: String,
    model: String,
    run_id: String,
    values: TurnValues,
) -> Result<Vec<String>, String> {
    let (selection, values) = match quick_reply_model(&registry) {
        Some(other) if other != model => (other, TurnValues::default()),
        _ => (model, values),
    };
    let facts = EngineModelFacts { values, ..EngineModelFacts::default() };
    let found = exactly(&registry, &selection, facts).await?;
    crate::prompt_refine::commands::reply_suggest_cloud(
        registry,
        found.provider_config,
        found.model,
        thread_id,
        run_id,
    )
    .await
}
