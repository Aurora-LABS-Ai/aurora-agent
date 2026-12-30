//! The window's starter-row commands. Written once in
//! [`crate::starter_prompts::commands`]; these hand them the managed state.

use std::sync::Arc;

use tauri::State;

use super::agent_v2::AgentRegistry;
use crate::starter_prompts::commands as core;
use crate::starter_prompts::log::OutcomeInput;

#[tauri::command]
pub async fn starter_prompts_cached(
    registry: State<'_, Arc<AgentRegistry>>,
    workspace_root: String,
    model: String,
) -> Result<core::StarterView, String> {
    core::starter_prompts_cached(registry.inner().clone(), workspace_root, model).await
}

#[tauri::command]
pub async fn starter_prompts_generate(
    registry: State<'_, Arc<AgentRegistry>>,
    config: crate::api::client::ProviderConfigSnapshot,
    model: String,
    workspace_root: String,
    run_id: String,
) -> Result<core::StarterView, String> {
    core::starter_prompts_generate(registry.inner().clone(), config, model, workspace_root, run_id).await
}

#[tauri::command]
pub async fn starter_prompts_outcome(
    registry: State<'_, Arc<AgentRegistry>>,
    workspace_root: String,
    outcome: OutcomeInput,
) -> Result<(), String> {
    core::starter_prompts_outcome(registry.inner().clone(), workspace_root, outcome).await
}
