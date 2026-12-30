//! The starter-row commands, written once; the window (`commands::starter_prompts`)
//! and `aurora serve` (`host_commands::composer`) both call these.
//!
//! The window sends only the project's folder and, to write, the chosen model.
//! Everything about the project is read here, so what leaves the machine is
//! decided in one place ([`super::brief`]).

use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;

use super::log::{self, OutcomeInput};
use super::{brief, store, StarterRow};
use crate::agent_runtime::host::AgentRegistry;
use crate::api::client::ProviderConfigSnapshot;

/// What the home screen draws.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StarterView {
    pub rows: Vec<StarterRow>,
    /// The rows were written from the project as it is now, by the model
    /// asked about. `false` means show them and write a new set.
    pub fresh: bool,
    pub generated_at: Option<String>,
    pub run_id: Option<String>,
}

fn workspace_dir(workspace_root: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(workspace_root.trim());
    if workspace_root.trim().is_empty() || !path.is_dir() {
        return Err(format!("{workspace_root} is not a folder"));
    }
    Ok(path)
}

/// The rows saved for this project, and whether they still fit it. No model
/// is called. `model` is the one currently picked: rows written by another
/// model count as stale, so changing the pick takes effect.
pub async fn starter_prompts_cached(
    registry: Arc<AgentRegistry>,
    workspace_root: String,
    model: String,
) -> Result<StarterView, String> {
    let workspace = workspace_dir(&workspace_root)?;
    tokio::task::spawn_blocking(move || {
        let store = registry.store_for_workspace(Some(&workspace_root)).map_err(|e| e.to_string())?;
        let project_dir = store.dir().to_path_buf();
        let Some(cached) = store::read(&project_dir) else {
            return Ok(StarterView { rows: Vec::new(), fresh: false, generated_at: None, run_id: None });
        };
        let now = store::fingerprint(&workspace, &project_dir, &store);
        let fresh = cached.fingerprint == now && cached.model == model;
        Ok(StarterView {
            rows: cached.rows,
            fresh,
            generated_at: Some(cached.generated_at),
            run_id: Some(cached.run_id),
        })
    })
    .await
    .map_err(|e| format!("starter lookup failed: {e}"))?
}

/// Read the project, ask `model` for four rows, log the run whole, and save
/// the rows for next time. Fails only when the run produced no row; the run
/// is logged either way.
pub async fn starter_prompts_generate(
    registry: Arc<AgentRegistry>,
    config: ProviderConfigSnapshot,
    model: String,
    workspace_root: String,
    run_id: String,
) -> Result<StarterView, String> {
    if model.trim().is_empty() {
        return Err("no model selected for starter rows".to_string());
    }
    let workspace = workspace_dir(&workspace_root)?;
    let gathered = tokio::task::spawn_blocking(move || {
        let store = registry.store_for_workspace(Some(&workspace_root)).map_err(|e| e.to_string())?;
        let project_dir = store.dir().to_path_buf();
        // Taken before reading, so a change made while the model is writing
        // makes these rows stale rather than hiding it.
        let fingerprint = store::fingerprint(&workspace, &project_dir, &store);
        let facts = brief::gather(&workspace, &project_dir, &store);
        Ok::<_, String>((project_dir, fingerprint, facts))
    })
    .await
    .map_err(|e| format!("starter brief failed: {e}"))??;
    let (project_dir, fingerprint, facts) = gathered;

    let run = super::run(&config, &model, &run_id, &facts).await;
    let error = run.record.error.clone();
    let record = run.record;
    let rows = run.rows;
    let dir = project_dir.clone();
    let saved_rows = rows.clone();
    let saved = tokio::task::spawn_blocking(move || {
        log::write_run(&dir, &record);
        if saved_rows.is_empty() {
            return None;
        }
        let cached = store::new_cache(fingerprint, &record.model, &record.run_id, saved_rows);
        if let Err(error) = store::write(&dir, &cached) {
            crate::logging::log_warn("starter_prompts", &format!("could not save the rows: {error}"));
        }
        Some(cached.generated_at)
    })
    .await
    .map_err(|e| format!("starter save failed: {e}"))?;

    if rows.is_empty() {
        let reason = error.unwrap_or_else(|| "no rows".to_string());
        crate::logging::log_warn(
            "starter_prompts",
            &format!("run {run_id} on {model} for {} wrote no rows: {reason}", project_dir.display()),
        );
        return Err(reason);
    }
    Ok(StarterView { rows, fresh: true, generated_at: saved, run_id: Some(run_id) })
}

/// Record what the person did with the rows: clicked one, opened a chat from
/// one, or asked for a new set.
pub async fn starter_prompts_outcome(
    registry: Arc<AgentRegistry>,
    workspace_root: String,
    outcome: OutcomeInput,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let store = registry.store_for_workspace(Some(&workspace_root)).map_err(|e| e.to_string())?;
        log::write_outcome(store.dir(), &outcome)
    })
    .await
    .map_err(|e| format!("starter outcome failed: {e}"))?
}
