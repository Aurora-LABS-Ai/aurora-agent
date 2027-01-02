//! Saved project indexes: every index on this computer, and deleting one. One
//! row says how many and how large; the list opens under it and scrolls inside
//! itself, so the page stays short however many projects there are.

use super::*;
use aurora_theme::TextRole as _;

/// More projects than this can be searched.
const SEARCHED_FROM: usize = 6;

impl CodeIndex {
    pub(super) fn read_storage(&mut self, cx: &mut Context<Agent>) {
        if self.reading_storage {
            return;
        }
        self.reading_storage = true;
        cx.spawn(async move |this, cx| {
            let Ok(host) = this.update(cx, |this, cx| this.store.read(cx).host.clone()) else {
                return;
            };
            let read = commands::index_storage(&*host).await;
            let _ = this.update(cx, |this, cx| {
                let index = &mut this.index;
                index.reading_storage = false;
                match read {
                    Ok(mut rows) => {
                        // Largest first: what is using the disk is what this is for.
                        rows.sort_by(|a, b| b.bytes.cmp(&a.bytes));
                        index.storage = Some(rows);
                    }
                    Err(e) => {
                        index.storage_note =
                            Some((true, format!("Could not read the saved indexes: {e}")));
                        index.storage.get_or_insert_with(Vec::new);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn delete(&mut self, row: StoredIndex, cx: &mut Context<Agent>) {
        self.storage_note = None;
        cx.spawn(async move |this, cx| {
            let Ok(host) = this.update(cx, |this, cx| this.store.read(cx).host.clone()) else {
                return;
            };
            let done = commands::delete_index_storage(&*host, &row.project_id).await;
            let _ = this.update(cx, |this, cx| {
                let index = &mut this.index;
                index.storage_note = Some(match done {
                    Ok(()) => (false, format!("Deleted the index of {}.", project_name(&row.workspace))),
                    Err(e) => (true, format!("Could not delete this index: {e}")),
                });
                index.read_storage(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn storage_block(&self, cx: &mut Context<Agent>) -> Block {
        let t = theme::get(cx).clone();
        let rows = self.storage.as_deref().unwrap_or_default();
        let total: u64 = rows.iter().map(|r| r.bytes).sum();
        let hint = match &self.storage {
            None => "Reading the saved indexes…".to_string(),
            Some(rows) if rows.is_empty() => "None yet.".to_string(),
            Some(rows) => format!(
                "{} project{} · {}",
                count(rows.len() as u64),
                if rows.len() == 1 { "" } else { "s" },
                size(total)
            ),
        };
        let open = self.storage_open && !rows.is_empty();
        let page = cx.entity();
        let toggle = ui::button(
            "index-list",
            if open { "Hide" } else { "Show" },
            ui::ButtonKind::Secondary,
            cx,
        )
        .disabled(rows.is_empty())
        .on_click(move |_, _, cx| {
            page.update(cx, |this, cx| {
                this.index.storage_open = !this.index.storage_open;
                if this.index.storage_open {
                    this.index.read_storage(cx);
                }
                cx.notify();
            });
        });
        // Every project is found by its folder, also while the list is shut.
        let folders: Vec<&str> = rows.iter().map(|r| r.workspace.as_str()).collect();
        let mut head = setting("Indexes on this PC")
            .words("saved project indexes disk size storage delete index")
            .words(&folders.join(" "))
            .hint(hint)
            .control(toggle);
        if open {
            head = head.below(self.storage_list(rows, cx));
        }
        if let Some((failed, note)) = &self.storage_note {
            head = if *failed {
                head.problem(Some(note.clone()))
            } else {
                head.below(
                    div()
                        .text_role(aurora_theme::Role::Help, cx)
                        .text_color(t.color.text_subtle)
                        .child(note.clone()),
                )
            };
        }
        Block::new("Saved indexes").tab(TAB).row(head, cx)
    }

    /// The projects, one line each, in a box that scrolls.
    fn storage_list(&self, rows: &[StoredIndex], cx: &mut Context<Agent>) -> Div {
        let t = theme::get(cx).clone();
        let needle = self.find.read(cx).value().trim().to_lowercase().replace('\\', "/");
        let visible: Vec<&StoredIndex> = rows
            .iter()
            .filter(|r| r.workspace.replace('\\', "/").to_lowercase().contains(&needle))
            .collect();
        let none = visible.is_empty().then(|| {
            div()
                .text_role(aurora_theme::Role::Help, cx)
                .text_color(t.color.text_subtle)
                .child(format!("No project matches “{needle}”."))
        });
        let mut lines = div().flex().flex_col().w_full().max_h(theme::BLOCK_MAX_HEIGHT);
        for row in visible {
            lines = lines.child(self.storage_line(row, cx));
        }
        div()
            .debug_selector(|| "index-storage".into())
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space.s2)
            .when(rows.len() >= SEARCHED_FROM, |list| {
                list.child(ui::search(&self.find).width(theme::MENU_WIDTH * 1.25))
            })
            .children(none)
            .child(ui::scroll_list("index-storage-list", lines))
    }

    fn storage_line(&self, row: &StoredIndex, cx: &mut Context<Agent>) -> Div {
        let t = theme::get(cx).clone();
        let mut detail = if row.building {
            "Indexing…".to_string()
        } else if row.bytes > 0 {
            let updated = row.updated_at.map(|at| format!(" · {}", when(at))).unwrap_or_default();
            format!("{}{updated}", size(row.bytes))
        } else {
            "No index".to_string()
        };
        if !row.workspace_exists {
            detail.push_str(" · folder is gone");
        }
        let (page, chosen) = (cx.entity(), row.clone());
        let delete = ui::button(
            SharedString::from(format!("delete-{}", row.project_id)),
            "Delete",
            ui::ButtonKind::Ghost,
            cx,
        )
        .disabled(row.building || row.bytes == 0)
        .on_click(move |_, window, cx| {
            let (page, chosen) = (page.clone(), chosen.clone());
            let name = project_name(&chosen.workspace);
            ui::confirm(
                window,
                cx,
                ui::Confirm {
                    title: format!("Delete the index of {name}?").into(),
                    message: "Your files and chats stay. The project is indexed again when it is needed.".into(),
                    action: "Delete index".into(),
                    destructive: true,
                },
                move |_, cx| {
                    let chosen = chosen.clone();
                    page.update(cx, |this, cx| this.index.delete(chosen, cx));
                },
            );
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space.s3)
            .child(
                div()
                    .id(SharedString::from(format!("index-of-{}", row.project_id)))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_role(aurora_theme::Role::Name, cx)
                    // Two projects can have the same name.
                    .tooltip(ui::tooltip(ui::path_words(&row.workspace)))
                    .child(project_name(&row.workspace)),
            )
            .child(
                div()
                    .flex_none()
                    .text_role(aurora_theme::Role::Quiet, cx)
                    .text_color(t.color.text_subtle)
                    .child(detail),
            )
            .child(delete)
    }
}
