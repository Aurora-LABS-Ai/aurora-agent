//! Folders in the index: the tree with its ticks, and Save and index again.

use super::*;
use aurora_theme::TextRole as _;

impl CodeIndex {
    pub(super) fn folders_block(&self, cx: &mut Context<Agent>) -> Block {
        let t = theme::get(cx).clone();
        let block = Block::new("Folders in the index").tab(TAB).description(
            "Untick a folder to leave it out.",
        );
        let Some(snapshot) = &self.snapshot else {
            return block;
        };
        let list = match &self.folders {
            None => {
                return block.row(
                    setting("Folders").hint("Reading this project's folders…"),
                    cx,
                )
            }
            Some(Err(error)) => {
                return block.row(setting("Folders").problem(Some(error.clone())), cx)
            }
            Some(Ok(list)) => list,
        };
        // Nothing listed means nothing has been indexed, not an empty project.
        if list.total_files == 0 && self.draft.is_empty() {
            return block.row(
                setting("Folders").hint(
                    "Index this project first, then choose folders.",
                ),
                cx,
            );
        }
        let enabled = snapshot
            .settings
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let disabled =
            self.busy || !enabled || building(snapshot.job.as_ref());
        let saved = excluded(snapshot);
        let dirty = !tree::same_folders(&self.draft, &saved);
        let known: BTreeSet<String> = list
            .folders
            .iter()
            .map(|f| tree::key(&f.path).to_lowercase())
            .collect();
        // Saved folders that are gone from the disk are shown, never dropped.
        let missing: Vec<String> = self
            .draft
            .iter()
            .filter(|f| {
                !known.contains(&tree::key(f).to_lowercase())
                    && !tree::left_out_by_parent(f, &self.draft)
            })
            .cloned()
            .collect();

        let mut rows: Vec<AnyElement> = Vec::new();
        for node in &tree::tree(&list.folders) {
            self.folder_row(node, 0, disabled, &mut rows, cx);
        }
        for path in &missing {
            rows.push(self.tick_line(path, path, "not found", 0, false, disabled, false, cx));
        }
        let body: AnyElement = if rows.is_empty() {
            div()
                .text_color(t.color.text_subtle)
                .child("This project has no folders.")
                .into_any_element()
        } else {
            let list = div()
                .flex()
                .flex_col()
                .w_full()
                .max_h(theme::BLOCK_MAX_HEIGHT)
                .children(rows);
            ui::scroll_list("index-folders", list).into_any_element()
        };

        let left_out: usize = self
            .draft
            .iter()
            .filter(|f| !tree::left_out_by_parent(f, &self.draft))
            .count();
        let removed = tree::left_out_files(&list.folders, &self.draft);
        let summary = if left_out == 0 {
            format!("All {} files are in.", count(list.total_files))
        } else {
            format!(
                "{left_out} folder{} left out. {} files stay in.",
                if left_out == 1 { "" } else { "s" },
                count(list.total_files.saturating_sub(removed))
            )
        };
        let page = cx.entity();
        let undo = dirty.then(|| {
            let (page, saved) = (page.clone(), saved.clone());
            ui::button("folders-undo", "Undo changes", ui::ButtonKind::Ghost, cx)
                .disabled(disabled)
                .on_click(move |_, _, cx| {
                    page.update(cx, |this, cx| {
                        this.index.draft = saved.clone();
                        cx.notify();
                    });
                })
        });
        let settings = snapshot.settings.clone();
        let draft = self.draft.clone();
        let save = ui::button("folders-save", "Save and index again", ui::ButtonKind::Primary, cx)
            .disabled(disabled || !dirty)
            .on_click(move |_, _, cx| {
                let mut settings = settings.clone();
                let keys: Vec<String> = draft.iter().map(|f| tree::key(f)).collect();
                settings.insert("excludedFolders".into(), json!(keys));
                page.update(cx, |this, cx| {
                    this.index.perform(Act::SaveAndBuild(settings), cx)
                });
            });

        block
            .row(
                setting("Folders")
                    .words("exclude leave out folders ignore skip")
                    .below(body),
                cx,
            )
            .row(
                setting("Save folders")
                    .hint(summary)
                    .control(
                        div()
                            .flex()
                            .gap(t.space.s2)
                            .children(undo)
                            .child(save),
                    )
                    .problem(self.action_error.clone()),
                cx,
            )
    }

    pub(super) fn folder_row(
        &self,
        node: &tree::Node,
        depth: usize,
        disabled: bool,
        rows: &mut Vec<AnyElement>,
        cx: &mut Context<Agent>,
    ) {
        let out = tree::left_out(&node.path, &self.draft);
        let by_parent = tree::left_out_by_parent(&node.path, &self.draft);
        let open = self.open.contains(&node.path);
        let mut counted = count(node.files);
        if out {
            counted.push_str(" · left out");
        } else if tree::has_left_out_child(&node.path, &self.draft) {
            counted.push_str(" · partly left out");
        }
        rows.push(self.tick_line(
            &node.path,
            &node.name,
            &counted,
            depth,
            !out,
            disabled || by_parent,
            !node.children.is_empty(),
            cx,
        ));
        if open {
            for child in &node.children {
                self.folder_row(child, depth + 1, disabled, rows, cx);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn tick_line(
        &self,
        path: &str,
        name: &str,
        counted: &str,
        depth: usize,
        ticked: bool,
        disabled: bool,
        opens: bool,
        cx: &mut Context<Agent>,
    ) -> AnyElement {
        let t = theme::get(cx).clone();
        let open = self.open.contains(path);
        let page = cx.entity();
        let chevron = opens.then(|| {
            let (page, path) = (page.clone(), path.to_string());
            ui::chevron_button(
                SharedString::from(format!("open-folder-{path}")),
                open,
                format!("Show folders inside {path}"),
                t.control.xs,
                cx,
            )
            .on_click(move |_, _, cx| {
                page.update(cx, |this, cx| {
                    if !this.index.open.remove(&path) {
                        this.index.open.insert(path.clone());
                    }
                    cx.notify();
                });
            })
        });
        let key = path.to_string();
        let tick = ui::tick_box(
            SharedString::from(format!("index-folder-{path}")),
            ticked,
            name.to_string(),
        )
        .disabled(disabled)
        .on_change(move |_, _, cx| {
            page.update(cx, |this, cx| {
                this.index.draft = tree::toggle(&this.index.draft, &key);
                cx.notify();
            });
        });
        div()
            .flex()
            .items_center()
            .gap(t.space.s2)
            .pl(t.space.s5 * depth as f32)
            .child(
                div()
                    .flex_none()
                    .w(t.control.xs.height)
                    .children(chevron),
            )
            .child(
                // A long name is cut before the count, never drawn over it;
                // the whole path is in its tooltip.
                div()
                    .id(SharedString::from(format!("index-name-{path}")))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .tooltip(ui::tooltip(path.to_string()))
                    .child(tick),
            )
            .child(
                div()
                    .flex_none()
                    .text_role(aurora_theme::Role::Quiet, cx)
                    .text_color(t.color.text_subtle)
                    .child(counted.to_string()),
            )
            .into_any_element()
    }
}
