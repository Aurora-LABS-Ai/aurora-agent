//! The Phone tab's live picture in the desktop window: frames of the phone's
//! screen on a Tauri binary `Channel` (8 bytes of width and height, then a
//! JPEG; `phone::panel::Frame::packed`). One picture at a time: watching again
//! (another phone, a new size) ends the previous stream.
//!
//! The rest of the panel's commands live in `phone::commands`, served in every
//! host.

use std::sync::LazyLock;

use tauri::ipc::{Channel, InvokeResponseBody};
use tokio_util::sync::CancellationToken;

static WATCH: LazyLock<parking_lot::Mutex<Option<CancellationToken>>> =
    LazyLock::new(|| parking_lot::Mutex::new(None));

/// Start sending `serial`'s screen (or the current phone's) to `on_frame`, at
/// most `max_width` × `max_height`. Returns at once; the stream runs until
/// `phone_panel_unwatch`, the next watch, or the window closing the channel.
/// A stream that breaks is reopened by the engine; what the window should show
/// meanwhile arrives in `aurora:phone-stream-state`.
#[tauri::command]
pub async fn phone_panel_watch(
    serial: Option<String>,
    max_width: u32,
    max_height: u32,
    on_frame: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    let cancel = CancellationToken::new();
    if let Some(previous) = WATCH.lock().replace(cancel.clone()) {
        previous.cancel();
    }
    tauri::async_runtime::spawn(async move {
        crate::phone::panel::watch(serial.as_deref(), max_width, max_height, cancel, |frame| {
            on_frame.send(InvokeResponseBody::Raw(frame.packed())).is_ok()
        })
        .await;
    });
    Ok(())
}

/// Stop the picture (the tab was closed or hidden).
#[tauri::command]
pub async fn phone_panel_unwatch() -> Result<(), String> {
    if let Some(previous) = WATCH.lock().take() {
        previous.cancel();
    }
    Ok(())
}
