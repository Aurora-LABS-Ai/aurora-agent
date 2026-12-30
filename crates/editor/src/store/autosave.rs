//! Auto save, as today's editor setting has it: off, after a pause, when the
//! tab is left, or when the window is left.

use std::time::Duration;

use aurora_host::Value;
use gpui_kit::*;
use serde_json::json;

use super::Editors;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AutoSave {
    #[default]
    Off,
    AfterDelay(Duration),
    /// Another tab is shown, or the window is left.
    OnFocusChange,
    OnWindowChange,
}

impl AutoSave {
    /// From the app's settings (`autoSave`, `autoSaveDelay`).
    pub fn from_settings(settings: &Value) -> Self {
        let delay = settings
            .get("autoSaveDelay")
            .and_then(Value::as_u64)
            .unwrap_or(1000);
        match settings.get("autoSave").and_then(Value::as_str) {
            Some("afterDelay") => Self::AfterDelay(Duration::from_millis(delay)),
            Some("onFocusChange") => Self::OnFocusChange,
            Some("onWindowChange") => Self::OnWindowChange,
            _ => Self::Off,
        }
    }
}

impl Editors {
    pub fn set_auto_save(&mut self, mode: AutoSave, cx: &mut Context<Self>) {
        self.auto_save = mode;
        for open in &self.open {
            open.document
                .update(cx, |document, _| document.auto_save = mode);
        }
    }

    /// Ask the engine what the setting is now. Also for the window, when its
    /// settings may have changed.
    pub fn read_auto_save(&mut self, cx: &mut Context<Self>) {
        let host = self.host.clone();
        let asked =
            cx.background_spawn(async move { host.call("get_app_settings", json!({})).await });
        self._settings = cx.spawn(async move |this, cx| {
            // Without an answer the setting stays as it was.
            if let Ok(settings) = asked.await {
                let _ = this.update(cx, |this, cx| {
                    this.set_auto_save(AutoSave::from_settings(&settings), cx)
                });
            }
        });
    }

    pub(super) fn window_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.is_window_active()
            || !matches!(
                self.auto_save,
                AutoSave::OnFocusChange | AutoSave::OnWindowChange
            )
        {
            return;
        }
        for open in &self.open {
            open.document
                .update(cx, |document, cx| document.auto_save_now(window, cx));
        }
    }
}
