//! The live picture for a window that has no IPC channel (the native one).
//! The desktop app's `commands::phone_panel` does the same job over Tauri.
//!
//! The stream runs on a runtime of its own that lives as long as the program:
//! the connection it opens is kept by [`super::manager`] and used again by
//! touches and the agent's tools, so it must not die with one watch.

use std::sync::LazyLock;

use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;

use super::panel;

static RUNTIME: LazyLock<Result<Runtime, String>> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name("phone-picture")
        .enable_all()
        .build()
        .map_err(|error| format!("The phone picture could not start: {error}"))
});

/// One running picture. Dropping it ends it, which is `phone_panel_unwatch`.
pub struct PhoneWatch(CancellationToken);

impl Drop for PhoneWatch {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// Send `serial`'s screen to `on_frame`, at most `max_width` × `max_height`:
/// each frame is the width and height (u32, little-endian) and then a JPEG, as
/// the desktop window receives them. `on_frame` returns `false` when nothing
/// draws any more. What happens to the stream meanwhile arrives in
/// `aurora:phone-stream-state`.
pub fn watch_frames(
    serial: String,
    max_width: u32,
    max_height: u32,
    mut on_frame: impl FnMut(Vec<u8>) -> bool + Send + 'static,
) -> Result<PhoneWatch, String> {
    let runtime = RUNTIME.as_ref().map_err(Clone::clone)?;
    let cancel = CancellationToken::new();
    let stopped = cancel.clone();
    runtime.spawn(async move {
        panel::watch(Some(&serial), max_width, max_height, stopped, move |frame| {
            on_frame(frame.packed())
        })
        .await;
    });
    Ok(PhoneWatch(cancel))
}
