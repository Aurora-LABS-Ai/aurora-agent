//! Saving without being asked. Only ever where an explicit save would go
//! through without a question: never over another version, never bringing back
//! a deleted file.

use gpui_kit::*;

use super::{Document, Problem};
use crate::store::AutoSave;

impl Document {
    /// The text was edited: save once typing has paused, if that is the setting.
    pub(super) fn auto_save_later(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let AutoSave::AfterDelay(delay) = self.auto_save else {
            return;
        };
        // Replacing the task restarts the wait.
        self.auto_timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update_in(cx, |this, window, cx| this.auto_save_now(window, cx));
        }));
    }

    pub(crate) fn auto_save_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dirty() && matches!(self.problem, None | Some(Problem::SaveFailed(_))) {
            // A failure shows above the text, as for any save.
            self.save(window, cx).detach();
        }
    }
}
