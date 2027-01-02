//! This project's index: how much it holds with its Index button, and its two
//! switches.

use super::*;
use aurora_theme::TextRole as _;

impl CodeIndex {
    pub(super) fn project_block(&self, cx: &mut Context<Agent>) -> Block {
        let block = Block::new("Code index")
            .tab(TAB)
            .description("Helps the agent find code. It stays on this PC.");
        let Some(snapshot) = &self.snapshot else {
            let row = setting("This project")
                .hint("Reading the index…")
                .problem(self.read_error.clone());
            return block.row(row, cx);
        };
        let on = |key: &str| snapshot.settings.get(key).and_then(Value::as_bool).unwrap_or(true);
        let (enabled, auto) = (on("enabled"), on("autoBuild"));

        let switch = |id: &'static str, name: &'static str, on: bool, key: &'static str, off: bool| {
            let page = cx.entity();
            let settings = snapshot.settings.clone();
            ui::switch(id, on, name)
                .disabled(off || self.busy)
                .on_change(move |on, _, cx| {
                    let mut settings = settings.clone();
                    settings.insert(key.to_string(), json!(on));
                    page.update(cx, |this, cx| this.index.perform(Act::Save(settings), cx));
                })
        };
        let use_it = switch(
            "index-enabled",
            "Use the code index in this project",
            enabled,
            "enabled",
            false,
        );
        let auto_build = switch(
            "index-auto",
            "Index automatically when needed",
            auto,
            "autoBuild",
            !enabled,
        );
        block
            .row(self.build_row(snapshot, enabled, cx), cx)
            .row(
                setting("Use the code index in this project")
                    .hint("Off, the agent uses plain text search.")
                    .control(use_it),
                cx,
            )
            .row(
                setting("Index automatically when needed")
                    .words("automatic indexing build")
                    .hint("Off, it is indexed only when you press the button above.")
                    .control(auto_build),
                cx,
            )
    }

    /// What the index holds, and the button that builds or stops.
    fn build_row(&self, snapshot: &BuildSnapshot, enabled: bool, cx: &mut Context<Agent>) -> Setting {
        let t = theme::get(cx).clone();
        let index = &snapshot.index;
        let job = snapshot.job.as_ref();
        let running = building(job);
        let page = cx.entity();
        let button = if running {
            ui::button("index-stop", "Stop", ui::ButtonKind::Secondary, cx)
                .disabled(self.busy)
                .on_click(move |_, _, cx| {
                    page.update(cx, |this, cx| this.index.perform(Act::Cancel, cx));
                })
        } else {
            let label = if self.busy {
                "Saving…"
            } else if index.built {
                "Index again"
            } else {
                "Index"
            };
            let kind = if index.built { ui::ButtonKind::Secondary } else { ui::ButtonKind::Primary };
            ui::button("index-build", label, kind, cx)
                .disabled(self.busy || self.limits_dirty(snapshot, cx) || !enabled)
                .on_click(move |_, _, cx| {
                    page.update(cx, |this, cx| this.index.perform(Act::Build, cx));
                })
        };
        let holds = if index.built {
            format!("{} files · {}", count(index.files), size(index.cache_bytes))
        } else {
            "Not indexed yet.".to_string()
        };
        let mut row = setting("This project")
            .words("status files size build rebuild index")
            .hint(holds)
            .control(button)
            .problem(self.action_error.clone().or_else(|| self.read_error.clone()));
        let Some(job) = job else {
            return row;
        };
        if running && job.total_files > 0 {
            row = row.below(ui::progress(
                "index-progress",
                "Indexing progress",
                job.completed_files as f32 / job.total_files as f32,
                cx,
            ));
        }
        match job.phase.as_str() {
            "failed" => row.problem(Some(progress_words(job))),
            // The figures above say it.
            "complete" => row,
            _ => row.below(
                div()
                    .text_role(aurora_theme::Role::Help, cx)
                    .text_color(t.color.text_subtle)
                    .child(progress_words(job)),
            ),
        }
    }
}
