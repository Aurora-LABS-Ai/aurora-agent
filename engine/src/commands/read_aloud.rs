//! Tauri IPC for read aloud. Thin wrappers over [`crate::read_aloud`].

use crate::read_aloud::{self, ReadAloudConfig, ReadAloudValidation};

/// Check the program, the model and the voices without starting anything.
#[tauri::command]
pub async fn read_aloud_validate(config: ReadAloudConfig) -> Result<ReadAloudValidation, String> {
    tokio::task::spawn_blocking(move || read_aloud::validate(&config))
        .await
        .map_err(|error| format!("The check did not finish: {error}"))
}

/// One sentence as 16-bit mono samples at 24 kHz, as raw bytes rather than
/// JSON: three seconds of speech is 144 KB.
#[tauri::command]
pub async fn read_aloud_speak(
    config: ReadAloudConfig,
    text: String,
    voice: String,
    speed: f32,
) -> Result<tauri::ipc::Response, String> {
    read_aloud::speak(&config, &text, &voice, speed)
        .await
        .map(tauri::ipc::Response::new)
}

/// End the voice program and give the graphics card back.
#[tauri::command]
pub async fn read_aloud_release() {
    read_aloud::release().await;
}
