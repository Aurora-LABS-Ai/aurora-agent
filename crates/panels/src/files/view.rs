use aurora_theme::{Role, TextRole};
use super::*;
use gpui_kit::prelude::FluentBuilder as _;
use ui::menu::{self, ContextMenuExt as _};

fn command(name: &str) -> Option<String> {
    if name.contains(['\r', '\n', '\x1b']) {
        return None;
    }
    let quoted = name.replace('\'', "''");
    match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "sh" => Some(format!("bash './{quoted}'")),
        "bat" | "cmd" | "ps1" => Some(format!("& './{quoted}'")),
        _ => None,
    }
}

impl Files {
    /// One row: the guides of the folders above it, its chevron, icon and
    /// name, and at the right end what changed. One fill across the whole row.
    fn draw_row(
        &self,
        index: usize,
        holding: &Option<(std::ops::Range<usize>, usize)>,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let row = &self.flat[index];
        let entry = &row.node;
        let dir = entry.is_dir;
        let state = self.bookmark.borrow();
        let expanded = state.open.contains(&entry.path);
        let chosen = state.chosen.as_ref() == Some(&entry.path);
        // The keyboard's place is outlined only while the keyboard is used: after
        // a click the row's own fill says it.
        let cursor = state.cursor.as_ref() == Some(&entry.path)
            && self.tree_focus.is_focused(window)
            && window.last_input_was_keyboard();
        drop(state);
        let glyph = if dir {
            ui::folder_icon(entry.path.clone(), expanded)
        } else {
            ui::file_icon(entry.path.clone())
        };
        let path = entry.path.clone();
        // As tall as its line of text and no more: VS Code's 22 at 13.
        let text = t.roles.get(Role::Name);
        let height = (text.size * ROW).round();
        let slot = theme::icon::MD;
        // Taken from the icon, not from `space`: compact spacing left levels
        // too close to tell apart.
        let step = slot * 0.8;
        // Very deep folders stop indenting, so names keep their room.
        let levels = row.depth.min((theme::MENU_WIDTH / step) as usize);
        let start = t.space.s1;
        let indent = start + step * levels as f32;
        let ink = self.ink(&path, dir, cx);
        let letter = self.mark(&path).filter(|_| !dir).map(|mark| match mark {
            "added" => "A",
            "untracked" => "U",
            "conflicted" => "!",
            "deleted" => "D",
            "renamed" => "R",
            "copied" => "C",
            _ => "M",
        });
        let (stem, extension) = match entry.name.rfind('.') {
            Some(at) if at > 0 && !dir => entry.name.split_at(at),
            _ => (entry.name.as_str(), ""),
        };
        let beside = indent + slot * 2. + t.space.s1 * 2. + theme::SCROLLBAR_WIDTH * 2.;
        let cut = self.width > px(0.) && {
            let mut face = window.text_style().font();
            face.family = text.font.clone();
            face.weight = text.weight;
            let run = TextRun {
                len: entry.name.len(),
                font: face,
                color: c.text,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let name: SharedString = entry.name.clone().into();
            let wide = window
                .text_system()
                .shape_line(name, text.size, &[run], None)
                .width;
            wide > self.width - beside
        };
        let guides = (0..levels).map(|level| {
            let strong = holding
                .as_ref()
                .is_some_and(|(rows, at)| *at == level && rows.contains(&index));
            div()
                .debug_selector(move || {
                    let weight = if strong { "strong-" } else { "" };
                    format!("{weight}guide-{index}-{level}")
                })
                .absolute()
                // Over the row's own 1px edge, so the line runs unbroken.
                .top(-theme::stroke::HAIRLINE)
                .bottom(-theme::stroke::HAIRLINE)
                // Under the middle of that folder's chevron.
                .left(start + step * level as f32 + slot / 2.)
                .w(theme::stroke::HAIRLINE)
                // `border` is made to be overlooked; a guide has to be found.
                .bg(if strong { c.text_subtle } else { c.border_strong })
        });
        let click = entry.clone();
        let mut line = div()
            .id(("file-row", index))
            .debug_selector(move || format!("file-{index}"))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(height)
            .pl(indent)
            // Nothing sits under the scrollbar.
            .pr(theme::SCROLLBAR_WIDTH)
            .gap(t.space.s1)
            .rounded(t.radius.sm)
            .text_role(Role::Name, cx)
            .text_color(ink.unwrap_or(c.text_row))
            .cursor_pointer()
            .border(theme::stroke::HAIRLINE)
            .border_color(if cursor { c.focus } else { c.transparent })
            .when(!chosen, |d| d.hover(move |d| d.bg(c.hover)))
            .when(chosen, |d| d.bg(c.selected))
            .active(move |d| d.bg(c.press))
            // Only for a name that does not fit.
            .when(
                cut && self.menu_on.as_deref() != Some(entry.path.as_str()),
                |d| d.tooltip(ui::tooltip(entry.name.clone())),
            )
            .children(guides)
            .child(
                div()
                    .flex_none()
                    .w(slot)
                    .flex()
                    .justify_center()
                    .text_color(c.text_muted)
                    .when(dir, |d| {
                        d.child(
                            ui::chevron(SharedString::from(format!("arrow-{}", entry.path)), expanded)
                                .size(theme::icon::SM),
                        )
                    }),
            )
            .child(glyph.size(slot))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    // A long name is cut before its extension.
                    .child(div().min_w_0().truncate().child(stem.to_owned()))
                    .child(
                        div()
                            .debug_selector(move || format!("extension-{index}"))
                            .flex_none()
                            .child(extension.to_owned()),
                    ),
            )
            .on_click(cx.listener(move |s, _, w, cx| {
                // The keyboard carries on from the row that was clicked.
                {
                    let mut state = s.bookmark.borrow_mut();
                    state.cursor = Some(click.path.clone());
                    if !click.is_dir {
                        state.chosen = Some(click.path.clone());
                    }
                }
                s.tree_focus.focus(w, cx);
                s.open(click.clone(), w, cx)
            }))
            // Dragged onto the message box, it is attached there.
            .on_drag(
                ui::DragPaths::new([std::path::PathBuf::from(&path)]),
                |drag, _, _, cx| drag.preview(cx),
            )
            .on_mouse_down(MouseButton::Right, {
                let path = entry.path.clone();
                cx.listener(move |s, _, _, cx| {
                    s.menu_on = Some(path.clone());
                    cx.notify();
                })
            })
            .on_hover(cx.listener(|s, over: &bool, _, cx| {
                if !*over && s.menu_on.take().is_some() {
                    cx.notify();
                }
            }));
        if self.filtering() {
            let rel = path
                .strip_prefix(&self.project.root)
                .unwrap_or(&path)
                .trim_start_matches(['/', '\\']);
            if let Some((prefix, _)) = rel.rsplit_once(['/', '\\']) {
                line = line.child(
                    div()
                        .max_w(theme::MENU_WIDTH)
                        .truncate()
                        .text_color(c.text_subtle)
                        .text_role(Role::Quiet, cx)
                        .child(prefix.to_owned()),
                );
            }
        }
        if let Some(hint) = row.hint {
            line = line.child(
                div()
                    .text_role(Role::Quiet, cx)
                    .text_color(c.text_muted)
                    .child(hint),
            );
        }
        // What changed, at the row's end: a letter for a file, a dot for a
        // folder with changes inside, both in the colour of the change.
        if let Some(ink) = ink {
            line = line.child(
                div()
                    .debug_selector(move || format!("git-{index}"))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .w(slot)
                    .text_role(Role::Quiet, cx)
                    .text_color(ink)
                    .child(match letter {
                        Some(letter) => div().child(letter),
                        None => div().size(t.space.s1h).rounded(t.radius.pill).bg(ink),
                    }),
            );
        }
        let editor = self.editor;
        let terminal = self.terminal;
        let dock = self.dock.clone();
        let cmd = if dir { None } else { command(&entry.name) };
        let files = cx.entity().downgrade();
        let cwd = if dir {
            path.clone()
        } else {
            std::path::Path::new(&path)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| self.project.root.clone())
        };
        line.context_menu(move |m, _, _| {
            let mut m = menu::roomy(m);
            if editor && !dir {
                let owner = dock.clone();
                let file = path.clone();
                m = m.item(menu::act(ui::Name::FileRead, "Open in editor").on_click(move |_, w, cx| {
                    let _ = owner.update(cx, |d, cx| d.open_file(&file, 1, 1, w, cx));
                }));
                m = m.separator();
            }
            if terminal {
                if let Some(run) = cmd.clone() {
                    let owner = dock.clone();
                    let folder = cwd.clone();
                    m = m.item(menu::act(ui::Name::Play, "Run in terminal").on_click(move |_, w, cx| {
                        let _ = owner.update(cx, |d, cx| {
                            d.terminal_at(folder.clone(), Some(run.clone()), w, cx)
                        });
                    }));
                }
                let owner = dock.clone();
                let folder = cwd.clone();
                m = m.item(
                    menu::act(ui::Name::Terminal, "Open in integrated terminal").on_click(move |_, w, cx| {
                        let _ =
                            owner.update(cx, |d, cx| d.terminal_at(folder.clone(), None, w, cx));
                    }),
                );
            }
            // The window answers these two itself, as for a project in the list.
            for (icon, label, command) in [
                (ui::Name::Folder, "Open in File Explorer", "reveal_in_explorer"),
                (ui::Name::External, "Open in external terminal", "open_in_terminal"),
            ] {
                let (files, at) = (files.clone(), path.clone());
                m = m.item(menu::act(icon, label).on_click(move |_, _, cx| {
                    let _ = files.update(cx, |s, cx| s.ask_desktop(command, at.clone(), cx));
                }));
            }
            let copy = path.clone();
            m.separator().item(
                menu::act(ui::Name::Copy, if dir { "Copy folder path" } else { "Copy path" }).on_click(
                    move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone())),
                ),
            )
        })
        .into_any_element()
    }
}

/// The row's height in lines of its text.
const ROW: f32 = 1.7;

impl Files {
    /// The colour of a path's change, or of the strongest one inside a folder.
    fn ink(&self, path: &str, folder: bool, cx: &App) -> Option<Hsla> {
        let c = theme::get(cx).color;
        let rel = path
            .strip_prefix(&self.project.root)
            .unwrap_or(path)
            .trim_start_matches(['/', '\\'])
            .replace('\\', "/");
        let status = if folder {
            self.inside.get(&rel)
        } else {
            self.git.get(&rel)
        }?;
        Some(match status.as_str() {
            "added" | "untracked" => c.added,
            "deleted" | "conflicted" => c.removed,
            "renamed" | "copied" => c.accent,
            _ => c.warning,
        })
    }
}

impl Render for Files {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let mut page = div()
            .flex()
            .flex_col()
            .size_full()
            .gap(t.space.s2)
            .px(t.space.s2)
            .py(t.space.s1)
            .text_role(Role::Name, cx)
            .text_color(t.color.text)
            .bg(t.color.rail);
        if self.project.root.is_empty() {
            return page.child(ui::empty_state(
                "No project open",
                "Pick a project for this chat to browse its files here.",
                None,
                cx,
            ));
        }
        let tools = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space.s1)
            .child(
                div()
                    .debug_selector(|| "files-search".into())
                    .min_w_0()
                    .flex_1()
                    // All the room beside the two buttons, as today (`flex: 1`).
                    .child(ui::search(&self.search).full()),
            )
            .when(!self.filtering(), |d| {
                d.child(
                    ui::icon_button(
                        "collapse",
                        ui::Name::ChevronsLeft,
                        "Collapse all folders",
                        t.control.sm,
                        cx,
                    )
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.bookmark.borrow_mut().open.clear();
                        s.tree.retain(|k, _| *k == s.project.root);
                        s.requests.retain(|k, _| *k == s.project.root);
                        s.flatten();
                        cx.notify();
                    })),
                )
            })
            .child(
                ui::icon_button("reload", ui::Name::Retry, "Refresh", t.control.sm, cx)
                    .on_click(cx.listener(|s, _, _, cx| s.refresh(cx))),
            );
        page = page.child(tools);
        for issue in self.issues.values() {
            page = page.child(ui::inline_error(issue.clone(), cx));
        }
        if self.flat.is_empty() {
            let message = if self.filtering() {
                if self.ranking.is_some() || self.index_request.is_some() {
                    "Indexing…".into()
                } else {
                    format!("No files match “{}”", self.bookmark.borrow().query.trim())
                }
            } else if !self.requests.is_empty() {
                "Loading…".into()
            } else if self.issues.contains_key(&self.project.root) {
                "Can't read folder".into()
            } else {
                "This folder is empty".into()
            };
            return page.child(
                div()
                    .p(t.space.s3)
                    .text_color(t.color.text_muted)
                    .child(message),
            );
        }
        let list = uniform_list(
            "tree",
            self.flat.len(),
            cx.processor(|s, range: std::ops::Range<usize>, window, cx| {
                let holding = s.holding_guide();
                range
                    .map(|i| s.draw_row(i, &holding, window, cx))
                    .collect()
            }),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0();
        let entity = cx.entity();
        let before = self.width;
        let measure = canvas(
            move |bounds, _, cx| {
                if bounds.size.width != before {
                    let width = bounds.size.width;
                    cx.defer(move |cx| {
                        entity.update(cx, |files, cx| {
                            files.width = width;
                            cx.notify();
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        page.child(
            div()
                .id("tree-keys")
                .debug_selector(|| "tree".into())
                // Tab comes here; arrows move, Right and Left unfold and fold,
                // Enter opens.
                .track_focus(&self.tree_focus)
                .on_key_down(cx.listener(Self::tree_key))
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(measure)
                .child(list)
                .child(ui::scroll_bars("tree-bar", &self.scroll)),
        )
    }
}
