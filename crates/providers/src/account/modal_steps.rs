//! What the Modal card does with the engine, one step at a time.

use std::time::Duration;

use aurora_models::{Model, Models, Provider};
use gpui_kit::BackgroundExecutor;
use serde_json::{json, Value};

use super::modal_data as data;

/// How a new token's first refusals start: Modal takes a few seconds to know it.
const REFUSED: &str = "Modal refused this token.";

pub(super) fn provider_of(models: &Models, id: &str) -> Provider {
    models.read(|s| s.provider(id).cloned()).unwrap_or_default()
}

pub(super) fn rows_of(models: &Models, id: &str) -> Vec<Model> {
    models.read(|s| s.models_of(id).into_iter().cloned().collect())
}

/// Puts the row on a workspace: its token, its gateway, its endpoints.
pub(super) async fn apply(
    models: &Models,
    id: &str,
    workspace: &str,
    token: &str,
    region: &str,
    rows: Vec<Model>,
) -> Result<(), String> {
    let (token, url) = (token.to_string(), data::gateway_url(region));
    let nickname = data::auto_nickname(provider_of(models, id).nickname.as_deref(), workspace);
    models
        .edit_provider(id, move |p| {
            p.api_key = token.clone();
            p.base_url = url.clone();
            if let Some(nickname) = &nickname {
                p.nickname = Some(nickname.clone());
            }
        })
        .await?;
    models.replace_models(id, rows, &Default::default()).await
}

/// Asks the gateway what the token can reach, and keeps the answer.
pub(super) async fn load_endpoints(
    models: &Models,
    id: &str,
    base_url: &str,
    token: &str,
    // Store the address too, once its gateway has answered.
    commit_url: bool,
    new_token: bool,
    executor: &BackgroundExecutor,
) -> Result<Option<String>, String> {
    if token.trim().is_empty() {
        return Err("Add this workspace's proxy token first.".into());
    }
    let host = models.host();
    let mut attempts = if new_token { 6 } else { 1 };
    let fresh = loop {
        let asked = host
            .call(
                "modal_workspace_models",
                json!({ "baseUrl": base_url, "token": token }),
            )
            .await;
        attempts -= 1;
        match asked {
            Err(e) if attempts > 0 && e.starts_with(REFUSED) => {
                executor.timer(Duration::from_millis(2500)).await; // theme-exempt: retry wait for Modal, not motion
            }
            other => break other?,
        }
    };
    let fresh = fresh.as_array().cloned().unwrap_or_default();
    let found = fresh
        .first()
        .and_then(|e| e["workspace"].as_str())
        .filter(|w| !w.is_empty())
        .map(str::to_string);
    let (rows, renames) = data::merge(id, &rows_of(models, id), &fresh)?;
    let nickname = found
        .as_deref()
        .and_then(|w| data::auto_nickname(provider_of(models, id).nickname.as_deref(), w));
    let url = commit_url.then(|| base_url.to_string());
    if nickname.is_some() || url.is_some() {
        models
            .edit_provider(id, move |p| {
                if let Some(url) = &url {
                    p.base_url = url.clone();
                }
                if let Some(nickname) = &nickname {
                    p.nickname = Some(nickname.clone());
                }
            })
            .await?;
    }
    models.replace_models(id, rows.clone(), &renames).await?;
    // The gateway has just said whose token this is: file it there.
    if let Some(workspace) = &found {
        let region = data::region_of(base_url).unwrap_or_else(|| data::DEFAULT_REGION.into());
        save_workspace(models, workspace, token, &region, &rows).await?;
    }
    Ok(found)
}

/// An empty token means "keep the one already kept for this workspace".
pub(super) async fn save_workspace(
    models: &Models,
    workspace: &str,
    token: &str,
    region: &str,
    rows: &[Model],
) -> Result<(), String> {
    let rows: Vec<Value> = rows.iter().map(data::saved_row).collect();
    models
        .host()
        .call(
            "modal_save_workspace",
            json!({ "workspace": workspace, "token": token, "region": region, "models": rows }),
        )
        .await
        .map(drop)
}

/// Creates a proxy token through a signed-in CLI profile.
pub(super) async fn new_token(models: &Models, profile: &str) -> Result<String, String> {
    let made = models
        .host()
        .call(
            "modal_cli_create_proxy_token",
            json!({ "profile": profile }),
        )
        .await?;
    made["bearer"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "Modal made a token but did not send it back.".into())
}
