//! "Send again" for a host that does not build requests: Retry and editing a
//! sent message, without cutting the saved chat first
//! ([`crate::agent_runtime::resend`]). Today's rewind command is unchanged.

use std::sync::Arc;

use super::engine_turn::{build_request, find_thread, plan_turn, SavedWindowPrefs};
use super::{resolve_engine_model, AgentRegistry, EngineTurn, EventEmitter, TurnDriver};
use crate::agent_runtime::resend::{kept_sentence, plain, unfinished, ChatStamp, Resend};
use crate::agent_runtime::turn_build::provider::EngineModelFacts;

fn path_of(registry: &AgentRegistry, thread_id: &str) -> Result<std::path::PathBuf, String> {
    let store = registry
        .require_store_for_thread(thread_id)
        .map_err(|e| e.to_string())?;
    Ok(store.session_path(thread_id))
}

/// The saved chat as it is now. Take it when the chat is shown, and hand it
/// back to [`engine_resend`]. A turn still finishing (after Stop, or the last
/// save after its closing event) is waited for, so the stamp is of the chat as
/// that turn left it.
pub async fn engine_chat_stamp(registry: Arc<AgentRegistry>, thread_id: String) -> Result<ChatStamp, String> {
    registry.wait_thread_idle(&thread_id).await;
    engine_recover_resend(registry.clone(), thread_id.clone()).await?;
    tokio::task::spawn_blocking(move || {
        ChatStamp::of(&path_of(&registry, &thread_id)?).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("the chat could not be read: {e}"))?
}

/// Send `turn` in place of the person's message `from_user_message` (0 is the
/// first) and all that followed it. `seen` is [`engine_chat_stamp`] of the chat
/// as the person saw it.
///
/// Everything that can refuse is checked before anything changes: a running
/// turn (here or in another Aurora), a chat that is not as it was seen, a
/// model that is not set up. The saved chat is then replaced in one step, and
/// the turn runs as [`super::engine_turn`] runs one, with its events. An error
/// after that is a failed turn: the new message is saved, and the old chat is
/// beside it for three days (`conversation.before-resend-<ms>.jsonl`).
pub async fn engine_resend<E: EventEmitter>(
    registry: Arc<AgentRegistry>,
    emitter: Arc<E>,
    turn: EngineTurn,
    from_user_message: usize,
    seen: ChatStamp,
) -> Result<(), String> {
    if registry.is_turn_active(&turn.thread_id) {
        return Err("This chat is still running. Stop it before sending again.".to_string());
    }
    let lookup_registry = registry.clone();
    let lookup = turn.clone();
    let seen_then = seen.clone();
    let (settings, prefs, plan) = tokio::task::spawn_blocking(move || {
        let existing = find_thread(&lookup_registry, &lookup.thread_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "that chat is not saved, so there is nothing to send again".to_string())?;
        let path = path_of(&lookup_registry, &lookup.thread_id)?;
        // The turn looks again under the chat's lock; this refuses early, before
        // a model is looked up.
        Resend::new(from_user_message, seen_then).check_file(&path).map_err(|e| plain(&e))?;
        let settings = lookup_registry.app_settings();
        let prefs = SavedWindowPrefs::load(&lookup_registry);
        let plan = plan_turn(&lookup, Some(&existing), &settings)?;
        lookup.check_attachments(plan.workspace.as_deref())?;
        Ok::<_, String>((settings, prefs, plan))
    })
    .await
    .map_err(|e| format!("sending again could not be set up: {e}"))??;

    let facts = EngineModelFacts {
        saved_fast: Some(Arc::new(prefs.fast.clone())),
        values: turn.values.clone(),
        ..EngineModelFacts::default()
    };
    let provider = plan.selection.split_once(':').map(|(provider, _)| provider);
    let model = resolve_engine_model(&registry, plan.selection.clone(), facts)
        .await?
        .filter(|found| Some(found.provider_id.as_str()) == provider)
        .ok_or_else(|| format!("{} is not a model that is set up here", plan.selection))?;
    let request = build_request(&turn, &plan, &settings, &prefs, model);
    let resend = Arc::new(Resend::new(from_user_message, seen));
    TurnDriver::new(registry, emitter)
        .run_turn_resending(request, resend.clone())
        .await
        .map(|_| ())
        .map_err(|error| if resend.restored() { kept_sentence(&error) } else { plain(&error) })
}

/// Before a chat is shown: if an Aurora was killed while sending again, with
/// nothing of the new reply saved, the old chat comes back. `true` when it did.
/// Does nothing while anyone holds the chat.
pub async fn engine_recover_resend(registry: Arc<AgentRegistry>, thread_id: String) -> Result<bool, String> {
    if registry.is_turn_active(&thread_id) {
        return Ok(false);
    }
    tokio::task::spawn_blocking(move || {
        let Some(store) = registry.store_for_thread(&thread_id).map_err(|e| plain(&e))? else {
            return Ok(false);
        };
        let restored = unfinished::recover(&store, &thread_id).map_err(|e| plain(&e))?;
        if restored {
            // A copy in memory is of the file as it was before.
            registry.forget_thread_runtime(&thread_id);
        }
        Ok(restored)
    })
    .await
    .map_err(|e| format!("the chat could not be checked: {e}"))?
}
