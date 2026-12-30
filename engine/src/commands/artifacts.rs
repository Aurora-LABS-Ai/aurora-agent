//! Artifact Canvas commands for the window. The bodies are written once in
//! `host_commands::conversation`; the store is
//! [`crate::agent_runtime::artifacts`], which `commands::artifacts::*` keeps
//! re-exporting for existing callers.

use std::sync::Arc;

use tauri::State;

use super::agent_v2::AgentRegistry;
pub use crate::agent_runtime::artifacts::*;
use crate::host_commands::conversation;

#[tauri::command]
pub async fn thread_artifact_list(
    thread_id: String,
    registry: State<'_, Arc<AgentRegistry>>,
) -> Result<ThreadArtifactBundle, String> {
    conversation::artifact_list(registry.inner().clone(), thread_id).await
}

#[tauri::command]
pub async fn thread_artifact_upsert(
    request: ArtifactUpsertRequest,
    registry: State<'_, Arc<AgentRegistry>>,
) -> Result<ThreadArtifactBundle, String> {
    conversation::artifact_upsert(registry.inner().clone(), request).await
}

#[tauri::command]
pub async fn thread_artifact_preview_patch(
    request: ArtifactUpsertRequest,
    registry: State<'_, Arc<AgentRegistry>>,
) -> Result<String, String> {
    conversation::artifact_preview_patch(registry.inner().clone(), request).await
}

#[tauri::command]
pub async fn thread_artifact_select(
    request: ArtifactSelectRequest,
    registry: State<'_, Arc<AgentRegistry>>,
) -> Result<ThreadArtifactBundle, String> {
    conversation::artifact_select(registry.inner().clone(), request).await
}

/// What `canvas_screenshot` (run by the window) asks the engine to photograph:
/// the canvas document the window built exactly as the Canvas panel builds it.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CanvasScreenshotRequest {
    pub thread_id: String,
    pub title: String,
    pub version_tag: String,
    pub html: String,
    /// CSS pixels; `services::canvas_capture::{MIN_WIDTH, MAX_WIDTH}`.
    pub width: u32,
    /// The colour behind the canvas (the window's canvas colour).
    pub background: String,
}

/// Draw a canvas off screen and return the tool result the model reads: one
/// `<aurora_image>` marker per part (saved in the conversation's `screenshots`
/// folder, like a browser capture) and a caption saying what was drawn.
#[tauri::command]
pub async fn canvas_screenshot(
    app: tauri::AppHandle,
    request: CanvasScreenshotRequest,
    registry: State<'_, Arc<AgentRegistry>>,
) -> Result<String, String> {
    use crate::services::canvas_capture;

    let shot = canvas_capture::capture(&app, &request.html, request.width, &request.background).await?;

    let registry = registry.inner().clone();
    let thread_id = request.thread_id.clone();
    let screenshots_dir = tokio::task::spawn_blocking(move || {
        registry
            .store_for_thread(&thread_id)
            .map_err(|e| e.to_string())
            .map(|store| {
                store.map(|store| {
                    crate::agent_runtime::session_store::screenshots_dir_in(store.dir(), &thread_id, store.layout())
                })
            })
    })
    .await
    .map_err(|e| format!("canvas screenshot: {e}"))??;

    crate::services::canvas_picture::result_text(
        &shot,
        &request.title,
        &request.version_tag,
        request.width,
        screenshots_dir.as_deref(),
    )
}
