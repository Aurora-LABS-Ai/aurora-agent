//! Tauri IPC for dictation on stop, over [`crate::speech`], and the agent
//! window's microphone permission.

use tauri::AppHandle;

use crate::speech::{
    self, SpeechRuntimeRequest, SpeechTranscribeRequest, SpeechTranscriptionResult,
    SpeechValidationResult,
};

#[tauri::command]
pub async fn speech_validate_config(
    request: SpeechRuntimeRequest,
) -> Result<SpeechValidationResult, String> {
    Ok(speech::validate_runtime(&request).await)
}

#[tauri::command]
pub async fn speech_transcribe_pcm(
    request: SpeechTranscribeRequest,
) -> Result<SpeechTranscriptionResult, String> {
    speech::transcribe_pcm(request).await
}

/// Install Aurora's native WebView microphone auto-grant handler on the agent
/// window's WebView.
///
/// The IDE main window gets this at startup (see `lib.rs::setup`), but the agent
/// window is usually created on demand from the frontend (`openAgentWindow` →
/// `new WebviewWindow(...)`), a path that never runs the Rust-side install. Without
/// it, the agent window's first `getUserMedia` call makes WebView2 (Windows) show
/// its own "…wants to use your microphone" prompt on top of Aurora's in-app gate,
/// which looks broken. The agent window calls this once on boot so its own
/// in-app modal is the only microphone prompt the user ever sees.
///
/// Best-effort and safe to call more than once: registering the handler twice is
/// harmless (WebView2 stops dispatching after the first sets an explicit state),
/// and a missing window or unsupported platform simply no-ops.
#[tauri::command]
pub fn install_agent_media_permission_handler(app: AppHandle) -> Result<(), String> {
    use tauri::Manager;
    match app.get_webview_window("agent-window") {
        Some(window) => {
            // The JS-created agent window misses every Rust-side install
            // that build-time windows get, so this command is its one
            // native-handler bootstrap: piggyback the renderer-crash
            // auto-reload handler (best-effort) alongside the mic grant.
            if let Err(err) =
                crate::services::webview_recovery::install_crash_recovery_handler(&window)
            {
                eprintln!("[aurora] failed to install webview crash recovery (agent): {err}");
            }
            crate::services::webview_permissions::install_permission_handler(&window)
        }
        None => Ok(()),
    }
}
