//! Search results: how much the agent receives per search.

use super::*;

impl CodeIndex {
    /// The typed limits, kept inside what the engine accepts.
    pub(super) fn typed_limits(&self, cx: &App) -> Option<(u64, u64)> {
        let read = |field: &Entity<ui::InputState>| field.read(cx).value().trim().parse::<u64>().ok();
        Some((read(&self.results)?, read(&self.bytes)?))
    }

    pub(super) fn limits_dirty(&self, snapshot: &BuildSnapshot, cx: &App) -> bool {
        self.limits.is_none()
            && self.typed_limits(cx).is_some_and(|typed| {
                typed
                    != (
                        whole(snapshot, "searchResults", 8),
                        whole(snapshot, "searchBytes", 24_000),
                    )
            })
    }

    pub(super) fn limits_block(&self, cx: &mut Context<Agent>) -> Block {
        let block = Block::new("Search results").tab(TAB).description(
            "What the agent gets from one search in this project.",
        );
        let Some(snapshot) = &self.snapshot else {
            return block;
        };
        let enabled = snapshot
            .settings
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let off = self.busy || !enabled;
        let valid = self
            .typed_limits(cx)
            .is_some_and(|(r, b)| (1..=20).contains(&r) && (2000..=64000).contains(&b));
        let dirty = self.limits_dirty(snapshot, cx);
        let page = cx.entity();
        let settings = snapshot.settings.clone();
        let typed = self.typed_limits(cx);
        let save = ui::button("limits-save", "Save settings", ui::ButtonKind::Primary, cx)
            .disabled(off || !dirty || !valid)
            .on_click(move |_, _, cx| {
                let Some((results, bytes)) = typed else { return };
                let mut settings = settings.clone();
                settings.insert("searchResults".into(), json!(results));
                settings.insert("searchBytes".into(), json!(bytes));
                page.update(cx, |this, cx| this.index.perform(Act::Save(settings), cx));
            });
        let field = |state: &Entity<ui::InputState>| {
            ui::field(state)
                .width(theme::MENU_WIDTH * 0.5)
                .disabled(off)
        };
        block
            .row(
                setting("Maximum results")
                    .hint("1 to 20 files.")
                    .control(field(&self.results)),
                cx,
            )
            .row(
                setting("Source output limit")
                    .hint("2,000 to 64,000 bytes.")
                    .control(field(&self.bytes)),
                cx,
            )
            .row(
                setting("Save search settings")
                    .control(save)
                    .problem((dirty && !valid).then(|| {
                        "Use 1 to 20 results and 2,000 to 64,000 bytes.".to_string()
                    })),
                cx,
            )
    }
}
