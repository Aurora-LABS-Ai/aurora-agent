//! A turn the engine builds from `{thread, message, mode}` alone.
//!
//! The desktop window still builds most of its request and lets the engine
//! compare (`engine_prompt.shadow`). A host with no window has nothing to
//! compare with: it names the conversation and the message, and the engine
//! fills in everything else from disk. The conversation's own sidecar gives
//! its project, model, mode and deep-research flag; Settings gives the rest
//! (compaction, file access, chapters, sub-agents, image providers); the
//! prompt, the tool list and the provider snapshot are the ported composers
//! (`turn_build`), switched on with no shadow.
//!
//! Transcript → Reply layout and the per-row Fast switches (Cursor, Codex)
//! are read from the copies the engine keeps of the window's preferences
//! (`clientPref:` rows, `kernel/lib/prefs/engine-prefs.ts`). Both change what
//! is sent: the layout adds a section to the system prompt, Fast changes the
//! wire id or the service tier. A conversation that moves between the window
//! and a host with no window must send the same prompt, or the provider's
//! cache of it starts over.
//!
//! What only a window knows, and what a turn here does without:
//! - Open files, inspector picks, `/` rules, skills and MCP names: none
//!   attached, so no per-message context.
//! - The window's clean-up of old model pins (`normalizeThreadModelSelection`:
//!   a Modal endpoint that moved, a Cursor or Antigravity tier stored in the
//!   pin) and Aurora Chat's shortlist: not ported yet. A pin that no longer
//!   names a row falls back the way the resolver does (the active model, then
//!   the first provider with a key).
//! - The deep-research seed: a new conversation has it only when the turn
//!   says so ([`EngineTurn::deep_research`]).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde_json::Value;

use super::{resolve_engine_model, AgentRegistry, EventEmitter, TurnDriver};
use crate::agent_runtime::error::RuntimeError;
use crate::agent_runtime::events::TurnCompletion;
use crate::agent_runtime::ipc::{AgentChatRequest, AgentExecutionMode, EnginePromptRequest};
use crate::agent_runtime::session_store::SessionMetadata;
use crate::agent_runtime::turn_build::context::MessageContextFacts;
use crate::agent_runtime::turn_build::project_rules::load_project_rules;
use crate::agent_runtime::turn_build::provider::values::TurnValues;
use crate::agent_runtime::turn_build::provider::{apply, EngineModelFacts, ResolvedTurnModel};
use crate::agent_runtime::turn_build::skills;
use crate::agent_runtime::types::{AttachedPromptChip, AttachedSelectedElement};
use crate::db::AppSettings;

/// What a host with no window says about a turn: the terminal app builds one
/// per message. Also the wire shape of the `agent_engine_turn` command
/// (camelCase).
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineTurn {
    pub thread_id: String,
    pub message: String,
    /// Agent, Plan or Chat. `None`: the conversation's own mode; for a new
    /// conversation, the mode Settings opens Build in.
    pub mode: Option<AgentExecutionMode>,
    /// The project, for a new project conversation. An existing one keeps
    /// its own; Aurora Chat has none.
    pub workspace: Option<String>,
    /// Which surface the message came from (`"web"` for a browser), told to
    /// the model in the message's `<message_source>`.
    pub client: Option<String>,
    /// The turn's id, when the caller wants to pick out this turn's events
    /// from the live stream before the turn starts (the terminal app). A
    /// fresh one otherwise.
    pub turn_id: Option<String>,
    /// A model picked for this conversation just now (`"providerId:modelKey"`),
    /// where the host has a model list of its own (the terminal app's Ctrl+K).
    /// It wins over the conversation's saved model, and the turn records it as
    /// the conversation's model from here on, as a pick in the window does.
    /// `None`: the saved model, then Settings'.
    #[serde(default)]
    pub model: Option<String>,
    /// Set when the turn is started by a background command ending and not by
    /// the person (the window's idle report, `useIdleProcessReport.ts`): the
    /// one line the transcript draws ("Finished pnpm test · exit 1").
    /// [`Self::message`] is then what the model reads: the id, the exit code
    /// and where the output is. The message is saved as a process event, not
    /// as words of the user's.
    #[serde(default)]
    pub process_report: Option<String>,
    /// Set when the turn is started by a sub-agent's report (the window's
    /// idle report, `useIdleSubagentReport.ts`): [`Self::message`] is the
    /// report as the model reads it, and the chat shows the agent's card.
    #[serde(default)]
    pub agent_report: Option<AgentReportTurn>,
    /// Skills attached to this message with `/`, by storage key.
    #[serde(default)]
    pub explicit_skill_keys: Vec<String>,
    /// Project rule files attached with `/`, by file name.
    #[serde(default)]
    pub attached_rule_files: Vec<String>,
    /// The picked page elements' chips, saved with the message so they come
    /// back when the chat is reopened. The model is told about them through
    /// `context`.
    #[serde(default)]
    pub attached_selected_elements: Vec<AttachedSelectedElement>,
    /// The pills of the message, saved with it.
    #[serde(default)]
    pub attached_prompt_chips: Vec<AttachedPromptChip>,
    /// What only the client knows about this message: open files, picked page
    /// elements, chipped MCP servers, `/image`.
    #[serde(default)]
    pub context: Option<MessageContextFacts>,
    /// Reasoning, thinking and Fast chosen for this turn's model, where the
    /// host keeps them itself. Absent: the model row's saved values.
    #[serde(default)]
    pub values: TurnValues,
    /// Start a NEW Aurora Chat conversation in deep research. Stamped on the
    /// conversation before its first turn and fixed from then on; an existing
    /// conversation, and every project one, ignores it.
    #[serde(default)]
    pub deep_research: bool,
    /// The `aurora agent` / MCP task this turn runs, for a window that runs
    /// them itself (`cli_delegate::outside`): its events go to the task's
    /// transcript and the model is told who sent the message.
    #[serde(default)]
    pub cli_task_id: Option<String>,
}

/// Which sub-agent a turn is about ([`EngineTurn::agent_report`]).
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentReportTurn {
    /// The one line the card shows.
    pub summary: String,
    pub agent: crate::agent_runtime::types::AgentReportMeta,
}

impl EngineTurn {
    /// The facts the message context is rendered from. `None` when the client
    /// gave none and attached nothing. Skills and rules need facts to ride
    /// with, so attaching one alone gives empty facts.
    fn context_facts(&self) -> Option<MessageContextFacts> {
        let attached = !self.explicit_skill_keys.is_empty() || !self.attached_rule_files.is_empty();
        self.context.clone().or_else(|| attached.then(MessageContextFacts::default))
    }

    /// A skill or rule that was attached and cannot be read stops the turn:
    /// running without it would look as if the model had it.
    pub(super) fn check_attachments(&self, workspace: Option<&str>) -> Result<(), String> {
        if !self.explicit_skill_keys.is_empty() {
            let known = skills::load_all_skills(workspace, skills::global_skills_root().as_deref());
            for key in &self.explicit_skill_keys {
                let wanted = skills::normalize_storage_key(key);
                if !known.iter().any(|s| skills::normalize_storage_key(&s.storage_key) == wanted) {
                    return Err(format!("The attached skill “{key}” cannot be read, so nothing was sent."));
                }
            }
        }
        if !self.attached_rule_files.is_empty() {
            let rules = workspace.map(|w| load_project_rules(std::path::Path::new(w))).unwrap_or_default();
            for file in &self.attached_rule_files {
                if !rules.iter().any(|rule| rule.filename == *file) {
                    return Err(format!(
                        "The attached rule “{file}” cannot be read, so nothing was sent."
                    ));
                }
            }
        }
        Ok(())
    }
}

/// An existing conversation, as the engine found it on disk.
#[derive(Debug, Clone)]
pub(super) struct ExistingThread {
    /// It lives in Aurora Chat's store, not a project's.
    pub in_chat_store: bool,
    pub meta: SessionMetadata,
}

/// What the turn runs as, decided before the model is resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TurnPlan {
    pub mode: AgentExecutionMode,
    pub workspace: Option<String>,
    /// `"providerId:modelKey"`: the conversation's pin, else Settings' model.
    pub selection: String,
    pub deep_research: bool,
}

pub(super) fn plan_turn(
    turn: &EngineTurn,
    existing: Option<&ExistingThread>,
    settings: &AppSettings,
) -> Result<TurnPlan, String> {
    let saved_mode = existing.and_then(|thread| {
        if thread.in_chat_store {
            Some(AgentExecutionMode::Chat)
        } else {
            thread.meta.execution_mode
        }
    });
    let mode = turn
        .mode
        .or(saved_mode)
        .unwrap_or(match settings.agent_execution_mode.as_str() {
            "plan" => AgentExecutionMode::Plan,
            _ => AgentExecutionMode::Agent,
        });

    if let Some(thread) = existing {
        if thread.in_chat_store != mode.is_chat() {
            return Err(format!(
                "conversation {} belongs to the other Aurora surface",
                turn.thread_id
            ));
        }
    }

    let workspace = if mode.is_chat() {
        None
    } else {
        existing
            .and_then(|thread| thread.meta.workspace_root.clone())
            .or_else(|| turn.workspace.clone())
            .filter(|root| !root.trim().is_empty())
    };
    if !mode.is_chat() && workspace.is_none() {
        return Err("a project conversation needs a project folder".to_string());
    }

    let named = |model: &String| !model.trim().is_empty();
    let selection = turn
        .model
        .clone()
        .filter(named)
        .or_else(|| existing.and_then(|thread| thread.meta.model.clone()).filter(named))
        .unwrap_or_else(|| settings.selected_model.clone());

    Ok(TurnPlan {
        mode,
        workspace,
        selection,
        deep_research: mode.is_chat()
            && existing.map_or(turn.deep_research, |thread| thread.meta.deep_research),
    })
}

/// The window's preferences that change what a turn sends, as the engine
/// keeps them. Missing or unreadable reads as the window's own default (off).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SavedWindowPrefs {
    /// `transcriptReplyLayout` in `aurora-agent-window-theme`.
    pub reply_layout: bool,
    /// `agw:cursor-fast`: model row id → Fast on (only `true` entries).
    pub fast: HashMap<String, bool>,
}

/// The engine-held key of the window's theme store (zustand `persist`).
const THEME_PREF_KEY: &str = "aurora-agent-window-theme";
/// `CURSOR_FAST_KEY` in `lib/model/cursor-fast.ts`.
const FAST_PREF_KEY: &str = "agw:cursor-fast";

impl SavedWindowPrefs {
    /// From the `clientPref:` values (key without the prefix → raw value).
    pub(super) fn from_values(values: &BTreeMap<String, String>) -> Self {
        let parse = |key: &str| values.get(key).and_then(|raw| serde_json::from_str::<Value>(raw).ok());
        let reply_layout = parse(THEME_PREF_KEY)
            .and_then(|theme| theme.get("state")?.get("transcriptReplyLayout")?.as_bool())
            .unwrap_or(false);
        // `readFastPreferences`: only a literal `true` switches a row on.
        let fast = parse(FAST_PREF_KEY)
            .and_then(|map| map.as_object().cloned())
            .map(|map| {
                map.into_iter()
                    .filter(|(_, on)| on.as_bool() == Some(true))
                    .map(|(row, _)| (row, true))
                    .collect()
            })
            .unwrap_or_default();
        Self { reply_layout, fast }
    }

    pub(super) fn load(registry: &AgentRegistry) -> Self {
        let mut found = Self::default();
        if let Some(db) = registry.settings_source() {
            db.with_db(&mut |db| match db.settings().client_prefs() {
                Ok(prefs) => found = Self::from_values(&prefs.values),
                Err(error) => crate::logging::log_warn(
                    "agent_v2",
                    &format!("could not read the window's saved preferences for a turn: {error}"),
                ),
            });
        }
        found
    }
}

/// The full request, from the plan, Settings and the resolved model. Every
/// engine part is on and none is a shadow.
pub(super) fn build_request(
    turn: &EngineTurn,
    plan: &TurnPlan,
    settings: &AppSettings,
    prefs: &SavedWindowPrefs,
    model: ResolvedTurnModel,
) -> AgentChatRequest {
    // Chat and Agent mode both carry `generate_image` (Agent behind
    // `tool_search`); Plan mode withholds it, so it gets no keys.
    let image_providers = if plan.mode != AgentExecutionMode::Plan {
        image_providers(settings)
    } else {
        Vec::new()
    };
    let mut request = AgentChatRequest {
        turn_id: turn
            .turn_id
            .clone()
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        thread_id: turn.thread_id.clone(),
        user_message: turn.message.clone(),
        // A background command's ending starts the turn as a process event,
        // exactly as the window sends it; anything else is the person.
        user_message_origin: match &turn.process_report {
            Some(_) => crate::agent_runtime::types::InjectedOrigin::Process,
            None => Default::default(),
        },
        user_message_summary: turn.process_report.clone(),
        user_message_agent: None,
        provider_id: String::new(),
        model: String::new(),
        model_selection: Some(plan.selection.clone()),
        workspace_path: plan.workspace.clone(),
        execution_mode: plan.mode,
        cli_task_id: turn.cli_task_id.clone(),
        provider_config: model.provider_config.clone(),
        system_prompt: None,
        ide_context: None,
        client: turn.client.clone(),
        tools: Vec::new(),
        temperature: None,
        max_output_tokens: None,
        thinking_enabled: None,
        thinking_budget_tokens: None,
        context_window: None,
        compaction_threshold_pct: Some(settings.compaction_threshold_pct as f32),
        compaction_summary_budget: u32::try_from(settings.compaction_summary_budget)
            .ok()
            .filter(|budget| *budget > 0),
        compaction_provider_config: None,
        workspace_access: Some(settings.workspace_access.clone())
            .filter(|access| !access.is_empty()),
        allow_outside_workspace: Some(settings.allow_outside_workspace),
        transcript_chapters: Some(settings.transcript_chapters),
        // The setting alone, as from the window: the prompt describes the
        // browser whenever this is on, and a conversation must send the same
        // prompt from every client or its cache starts over. Where this host
        // has no browser the calls answer at once with where it lives
        // (`tool_search::catalog::missing_tool_message`), and the message's
        // `<message_source>` tells the model which surface it came from.
        browser_tools: Some(settings.browser_tools),
        // The phone needs no window, so the setting alone decides it.
        phone_tools: Some(settings.phone_tools),
        defer_tools: Some(settings.defer_tools),
        engine_prompt: Some(EnginePromptRequest {
            reply_layout: prefs.reply_layout,
            deep_research: plan.deep_research,
            explicit_skill_keys: turn.explicit_skill_keys.clone(),
            attached_rule_files: turn.attached_rule_files.clone(),
            context: turn.context_facts(),
            // Resolved here already, so a turn nothing resolves for fails
            // before it starts instead of running on an empty snapshot.
            model: None,
            mcp: true,
            tools: true,
            shadow: false,
        }),
        attached_selected_elements: Some(turn.attached_selected_elements.clone())
            .filter(|elements| !elements.is_empty()),
        attached_prompt_chips: Some(turn.attached_prompt_chips.clone())
            .filter(|chips| !chips.is_empty()),
        image_providers,
        subagents_enabled: Some(settings.subagents_enabled),
        subagent_model: settings.subagent_model.clone(),
        no_window: true,
    };
    apply(&mut request, model);
    // A sub-agent's report starts the turn: saved as its own block, drawn as
    // the agent's card, exactly as the window sends it.
    if let Some(report) = &turn.agent_report {
        request.user_message_origin = crate::agent_runtime::types::InjectedOrigin::Subagent;
        request.user_message_summary = Some(report.summary.clone());
        request.user_message_agent = Some(report.agent.clone());
    }
    request
}

/// Settings' image providers, which Rust otherwise holds opaquely.
fn image_providers(
    settings: &AppSettings,
) -> Vec<crate::tools::image::config::ImageProviderConfig> {
    if settings.image_providers.is_null() {
        return Vec::new();
    }
    serde_json::from_value(settings.image_providers.clone()).unwrap_or_else(|error| {
        crate::logging::log_warn(
            "agent_v2",
            &format!("could not read the image providers for a turn: {error}"),
        );
        Vec::new()
    })
}

impl<E: EventEmitter> TurnDriver<E> {
    /// Run a turn the engine builds itself: the host names the conversation
    /// and the message, nothing else. See the module docs for what is read
    /// from disk and what a window-less turn goes without.
    pub async fn run_engine_turn(&self, turn: EngineTurn) -> Result<TurnCompletion, RuntimeError> {
        // A send-again left unfinished by a killed Aurora is settled before
        // this message joins the chat.
        if let Err(error) = super::engine_resend::engine_recover_resend(self.registry.clone(), turn.thread_id.clone()).await {
            crate::logging::log_warn("agent_runtime.resend", &error);
        }
        let registry = self.registry.clone();
        let lookup = turn.clone();
        let (settings, prefs, plan, new_chat) = tokio::task::spawn_blocking(move || {
            let settings = registry.app_settings();
            let prefs = SavedWindowPrefs::load(&registry);
            let existing = find_thread(&registry, &lookup.thread_id)?;
            let plan = plan_turn(&lookup, existing.as_ref(), &settings)
                .map_err(RuntimeError::InvalidState)?;
            lookup
                .check_attachments(plan.workspace.as_deref())
                .map_err(RuntimeError::InvalidState)?;
            Ok::<_, RuntimeError>((settings, prefs, plan, existing.is_none()))
        })
        .await
        .map_err(|error| RuntimeError::InvalidState(format!("the turn setup stopped: {error}")))??;

        let facts = EngineModelFacts {
            saved_fast: Some(Arc::new(prefs.fast.clone())),
            values: turn.values.clone(),
            ..EngineModelFacts::default()
        };
        let model = resolve_engine_model(&self.registry, plan.selection.clone(), facts)
            .await
            .map_err(RuntimeError::InvalidState)?
            .ok_or_else(|| {
                RuntimeError::InvalidState(format!(
                    "no model to run on: {} names no provider, and no provider has an API key",
                    plan.selection
                ))
            })?;

        // The stamp is written before the first turn, so the next turn (and a
        // reopened chat) is framed as this one was.
        if new_chat && plan.deep_research {
            let registry = self.registry.clone();
            let thread = turn.thread_id.clone();
            tokio::task::spawn_blocking(move || {
                let store = registry.chat_store();
                store.ensure_thread(&thread, None, None)?;
                store.mark_deep_research(&thread).map(drop)
            })
            .await
            .map_err(|error| {
                RuntimeError::InvalidState(format!("the turn setup stopped: {error}"))
            })??;
        }

        let request = build_request(&turn, &plan, &settings, &prefs, model);
        self.run_turn(request).await
    }
}

/// The Providers page's "Test" for a saved model: its settings are built the
/// way a turn builds them, and one short real request is made. A pick that is
/// not set up is refused; a turn's fallback to another model would test the
/// wrong one.
pub(crate) async fn test_saved_model(
    registry: &Arc<AgentRegistry>,
    selection: String,
) -> Result<crate::api::provider_test::ProviderTestReport, String> {
    let (config, model) = saved_model_config(registry, selection).await?;
    crate::api::provider_test::provider_test_model(config, model).await
}

/// The settings and wire model of one saved `provider:model`, built the way a
/// turn builds them. A pick that is not set up is refused. For the side tasks a
/// host with no window runs on a model the person named (a chat's title, the
/// prompt rewriter).
pub async fn saved_model_config(
    registry: &Arc<AgentRegistry>,
    selection: String,
) -> Result<(crate::api::client::ProviderConfigSnapshot, String), String> {
    let (provider_id, key) = selection
        .split_once(':')
        .ok_or_else(|| format!("{selection} is not a provider and a model"))?;
    let lookup = registry.clone();
    let (prefs, rows) = tokio::task::spawn_blocking(move || {
        let db = lookup
            .settings_source()
            .ok_or_else(|| "no database for the provider rows".to_string())?;
        let rows = crate::agent_runtime::turn_build::provider::ProviderRows::load(&db)?;
        Ok::<_, String>((SavedWindowPrefs::load(&lookup), rows))
    })
    .await
    .map_err(|error| format!("the model lookup stopped: {error}"))??;
    // Cursor's models live in its own catalogue, not in the model rows.
    let saved = provider_id == "cursor"
        || rows.models.iter().any(|m| m.provider_id == provider_id && m.model_key == key)
        || rows.providers.iter().any(|p| p.id == provider_id && p.model == key);
    let facts = EngineModelFacts {
        saved_fast: Some(Arc::new(prefs.fast)),
        ..EngineModelFacts::default()
    };
    let found = resolve_engine_model(registry, selection.clone(), facts)
        .await?
        .filter(|model| saved && model.provider_id == provider_id)
        .ok_or_else(|| format!("{selection} is not a model that is set up here"))?;
    Ok((found.provider_config, found.model))
}

pub(super) fn find_thread(
    registry: &Arc<AgentRegistry>,
    thread_id: &str,
) -> Result<Option<ExistingThread>, RuntimeError> {
    let Some(store) = registry.store_for_thread(thread_id)? else {
        return Ok(None);
    };
    Ok(Some(ExistingThread {
        in_chat_store: Arc::ptr_eq(&store, registry.chat_store()),
        meta: store.load_metadata(thread_id)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> AppSettings {
        AppSettings {
            selected_model: "oa:gpt-5".into(),
            ..AppSettings::default()
        }
    }

    fn turn(mode: Option<AgentExecutionMode>, workspace: Option<&str>) -> EngineTurn {
        EngineTurn {
            thread_id: "t-1".into(),
            message: "hello".into(),
            mode,
            workspace: workspace.map(str::to_string),
            client: Some("web".into()),
            turn_id: None,
            model: None,
            process_report: None,
            ..EngineTurn::default()
        }
    }

    /// With nothing attached the request carries what it carried before these
    /// fields existed: no message context, no skills, no rules, no chips.
    #[test]
    fn a_turn_with_nothing_attached_is_unchanged() {
        let bare = turn(Some(AgentExecutionMode::Agent), Some("E:/work"));
        assert_eq!(bare.context_facts(), None);
        assert_eq!(bare.check_attachments(None), Ok(()));
        let from_json: EngineTurn =
            serde_json::from_value(serde_json::json!({"threadId": "t", "message": "hi"})).unwrap();
        assert_eq!(from_json.context, None);
        assert!(from_json.explicit_skill_keys.is_empty() && from_json.attached_rule_files.is_empty());
        assert!(from_json.attached_selected_elements.is_empty() && from_json.attached_prompt_chips.is_empty());
    }

    fn existing(in_chat_store: bool, edit: impl FnOnce(&mut SessionMetadata)) -> ExistingThread {
        let mut meta = SessionMetadata::new("t-1");
        edit(&mut meta);
        ExistingThread { in_chat_store, meta }
    }

    #[test]
    fn a_new_project_chat_runs_on_the_settings_model_in_its_project() {
        let plan = plan_turn(&turn(None, Some("E:/work")), None, &settings()).unwrap();
        assert_eq!(
            plan,
            TurnPlan {
                mode: AgentExecutionMode::Agent,
                workspace: Some("E:/work".into()),
                selection: "oa:gpt-5".into(),
                deep_research: false,
            }
        );
    }

    #[test]
    fn a_new_build_chat_opens_in_the_mode_settings_names() {
        let mut settings = settings();
        settings.agent_execution_mode = "plan".into();
        let plan = plan_turn(&turn(None, Some("E:/work")), None, &settings).unwrap();
        assert_eq!(plan.mode, AgentExecutionMode::Plan);
    }

    #[test]
    fn an_existing_conversation_keeps_its_project_model_and_mode() {
        let thread = existing(false, |meta| {
            meta.workspace_root = Some("E:/theirs".into());
            meta.model = Some("an:claude".into());
            meta.execution_mode = Some(AgentExecutionMode::Plan);
        });
        let plan = plan_turn(&turn(None, Some("E:/other")), Some(&thread), &settings()).unwrap();
        assert_eq!(plan.mode, AgentExecutionMode::Plan);
        assert_eq!(plan.workspace.as_deref(), Some("E:/theirs"));
        assert_eq!(plan.selection, "an:claude");
    }

    /// The terminal app's model list: a pick made there runs this turn,
    /// whatever the conversation was on and whatever Settings names.
    #[test]
    fn a_model_picked_for_the_turn_wins_over_the_saved_one() {
        let thread = existing(false, |meta| {
            meta.workspace_root = Some("E:/theirs".into());
            meta.model = Some("an:claude".into());
        });
        let mut picked = turn(None, Some("E:/work"));
        picked.model = Some("ds:flash".into());
        assert_eq!(plan_turn(&picked, Some(&thread), &settings()).unwrap().selection, "ds:flash");
        assert_eq!(plan_turn(&picked, None, &settings()).unwrap().selection, "ds:flash");
        picked.model = Some("  ".into());
        assert_eq!(plan_turn(&picked, Some(&thread), &settings()).unwrap().selection, "an:claude", "an empty pick is no pick");
    }

    #[test]
    fn an_aurora_chat_conversation_is_chat_with_no_project() {
        let thread = existing(true, |meta| meta.deep_research = true);
        let plan = plan_turn(&turn(None, Some("E:/work")), Some(&thread), &settings()).unwrap();
        assert_eq!(plan.mode, AgentExecutionMode::Chat);
        assert_eq!(plan.workspace, None);
        assert!(plan.deep_research);
    }

    #[test]
    fn a_turn_cannot_move_a_conversation_to_the_other_surface() {
        let thread = existing(true, |_| {});
        let error = plan_turn(&turn(Some(AgentExecutionMode::Agent), Some("E:/w")), Some(&thread), &settings())
            .unwrap_err();
        assert!(error.contains("other Aurora surface"), "{error}");
    }

    #[test]
    fn a_project_conversation_without_a_folder_is_refused() {
        let error = plan_turn(&turn(None, None), None, &settings()).unwrap_err();
        assert!(error.contains("project folder"), "{error}");
    }

    fn resolved() -> ResolvedTurnModel {
        ResolvedTurnModel {
            provider_id: "oa".into(),
            model: "gpt-5".into(),
            provider_config: crate::api::ProviderConfigSnapshot {
                provider_id: "oa".into(),
                provider_type: None,
                base_url: "https://api.example.com/v1".into(),
                api_key: "sk-test".into(),
                api_keys: None,
                model: "gpt-5".into(),
                custom_headers: None,
                custom_params: None,
                default_temperature: None,
                default_max_tokens: None,
                supports_thinking: false,
                reasoning: None,
                supports_vision: false,
                tool_images_in_result: false,
            },
            temperature: Some(0.5),
            max_output_tokens: 64_000,
            context_window: 262_000,
            thinking_enabled: Some(false),
            thinking_budget_tokens: None,
            compaction_provider_config: None,
        }
    }

    #[test]
    fn the_request_turns_every_engine_part_on_with_no_shadow() {
        let mut settings = settings();
        settings.workspace_access = "read".into();
        settings.transcript_chapters = true;
        settings.subagents_enabled = true;
        let turn = turn(None, Some("E:/work"));
        let plan = plan_turn(&turn, None, &settings).unwrap();
        let request = build_request(&turn, &plan, &settings, &SavedWindowPrefs::default(), resolved());

        let engine = request.engine_prompt.as_ref().expect("engine parts on");
        assert!(engine.tools && engine.mcp && !engine.shadow);
        assert!(engine.model.is_none(), "the model was resolved before the request");
        assert_eq!(request.system_prompt, None);
        assert_eq!(request.model, "gpt-5");
        assert_eq!(request.provider_config.api_key, "sk-test");
        assert_eq!(request.model_selection.as_deref(), Some("oa:gpt-5"));
        assert_eq!(request.context_window, Some(262_000));
        assert_eq!(request.workspace_path.as_deref(), Some("E:/work"));
        assert_eq!(request.workspace_access.as_deref(), Some("read"));
        assert_eq!(request.transcript_chapters, Some(true));
        assert_eq!(request.subagents_enabled, Some(true));
        assert_eq!(request.client.as_deref(), Some("web"));
        assert_eq!(request.user_message_origin, crate::agent_runtime::types::InjectedOrigin::User, "a turn the person started");
    }

    /// The terminal app wakes the agent when a background command ends, as
    /// the window does. That turn's message is a process event with its own
    /// one-line summary, never words put in the user's mouth.
    #[test]
    fn a_turn_started_by_a_background_command_ending_is_a_process_event() {
        let settings = settings();
        let mut turn = turn(None, Some("E:/work"));
        turn.message = "The background process \"Build installer\" (id bg-1) has ended with exit code 0.".into();
        turn.process_report = Some("Finished Build installer · exit 0".into());
        let plan = plan_turn(&turn, None, &settings).unwrap();
        let request = build_request(&turn, &plan, &settings, &SavedWindowPrefs::default(), resolved());
        assert_eq!(request.user_message_origin, crate::agent_runtime::types::InjectedOrigin::Process);
        assert_eq!(request.user_message_summary.as_deref(), Some("Finished Build installer · exit 0"));
        assert!(request.user_message.contains("id bg-1"), "the model reads the id and the exit code");
    }

    /// The browser section of the prompt follows the setting alone, as from
    /// the window, so a conversation moved here keeps its cached prompt.
    /// Whether this host has a browser decides only what a call answers.
    #[test]
    fn browser_tools_follow_the_setting_whatever_the_host_has() {
        let mut settings = settings();
        assert!(settings.browser_tools, "on by default in Settings");
        let turn = turn(None, Some("E:/work"));
        let plan = plan_turn(&turn, None, &settings).unwrap();
        let prefs = SavedWindowPrefs::default();
        assert_eq!(build_request(&turn, &plan, &settings, &prefs, resolved()).browser_tools, Some(true));
        settings.browser_tools = false;
        assert_eq!(build_request(&turn, &plan, &settings, &prefs, resolved()).browser_tools, Some(false));
    }

    fn saved(entries: &[(&str, &str)]) -> SavedWindowPrefs {
        SavedWindowPrefs::from_values(
            &entries.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        )
    }

    /// The layout adds a section to the system prompt: a conversation moved
    /// here from a window with it on must keep it, or its cached prompt
    /// starts over.
    #[test]
    fn the_saved_reply_layout_reaches_the_prompt_request() {
        let prefs = saved(&[(
            THEME_PREF_KEY,
            r#"{"state":{"activeThemeId":"agent-dark","transcriptReplyLayout":true},"version":3}"#,
        )]);
        assert!(prefs.reply_layout);
        let settings = settings();
        let turn = turn(None, Some("E:/work"));
        let plan = plan_turn(&turn, None, &settings).unwrap();
        let request = build_request(&turn, &plan, &settings, &prefs, resolved());
        assert!(request.engine_prompt.expect("engine parts on").reply_layout);
    }

    #[test]
    fn missing_or_broken_preferences_read_as_the_windows_defaults() {
        assert_eq!(saved(&[]), SavedWindowPrefs::default());
        let broken = saved(&[(THEME_PREF_KEY, "{not json"), (FAST_PREF_KEY, "[1,2]")]);
        assert_eq!(broken, SavedWindowPrefs::default());
        let off = saved(&[(THEME_PREF_KEY, r#"{"state":{"transcriptReplyLayout":false}}"#)]);
        assert!(!off.reply_layout);
    }

    #[test]
    fn only_a_literal_true_switches_fast_on() {
        let prefs = saved(&[(
            FAST_PREF_KEY,
            r#"{"cursor::composer-2.5":true,"codex::gpt-6.1-sol":false,"codex::gpt-6-astra":"true"}"#,
        )]);
        assert_eq!(prefs.fast, HashMap::from([("cursor::composer-2.5".to_string(), true)]));
    }
}
