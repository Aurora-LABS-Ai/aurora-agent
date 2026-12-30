//! The chat list: the header buttons, the search box and the project groups.
//! The rows come from `rail.rs`; all are one height, in a virtual list.

use std::rc::Rc;
use std::time::Instant;

use aurora_chat_surface::SurfaceSwitcher;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use aurora_ui::menu::{self, ContextMenuExt as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    div, prelude::FluentBuilder as _, uniform_list, AnyElement, ClipboardItem, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, UniformListScrollHandle,
};

use crate::{
    archive_rows,
    chat_menu::ChatMenu,
    rail::{Row, Sort},
    reach,
    shell::Shell,
    sliding::sliding,
};

pub struct Sidebar<'a> {
    pub width: Pixels,
    pub rows: Vec<Row>,
    pub sort: Sort,
    pub any_open: bool,
    /// The engine is up, so chats can be made and projects added.
    pub ready: bool,
    pub search: &'a Entity<ui::InputState>,
    pub scroll: &'a UniformListScrollHandle,
    /// The chat whose name is being typed, and the box for it.
    pub renaming: Option<(String, Entity<ui::InputState>)>,
    /// (folder, name) of every project, for "Move to".
    pub projects: Vec<(String, String)>,
    /// Build or Aurora Chat, over the list.
    pub switcher: Entity<SurfaceSwitcher>,
    /// Aurora Chat: "New chat" where Build adds a project; nothing to order.
    pub chat: bool,
    /// The row under the pointer, and since when.
    pub hovered: Option<(SharedString, Instant)>,
}

/// What a row needs besides its own data.
struct Extra {
    renaming: Option<(String, Entity<ui::InputState>)>,
    projects: Vec<(String, String)>,
    hovered: Option<(SharedString, Instant)>,
}

impl Extra {
    fn over(&self, key: &str) -> Option<Instant> {
        self.hovered
            .as_ref()
            .filter(|(of, _)| of.as_ref() == key)
            .map(|(_, since)| *since)
    }
}

/// A row's name: cut where it stands, and sliding to show its end while the
/// row is under the pointer.
fn name(text: SharedString, over: Option<Instant>) -> AnyElement {
    let room = div().flex().flex_1().min_w_0();
    match over {
        Some(since) => room.child(sliding(text, since)),
        None => room.child(div().flex_1().min_w_0().truncate().child(text)),
    }
    .into_any_element()
}

impl Shell {
    fn hover_row(&mut self, key: &SharedString, over: bool, cx: &mut Context<Self>) {
        if over {
            self.hovered_row = Some((key.clone(), Instant::now()));
        } else if self.hovered_row.as_ref().is_some_and(|(of, _)| of == key) {
            self.hovered_row = None;
        } else {
            return;
        }
        cx.notify();
    }
}

pub fn sidebar(side: Sidebar, cx: &mut Context<Shell>) -> impl IntoElement {
    let t = theme::get(cx);
    let (space, color, control) = (t.space, t.color, t.control);
    let ready = side.ready;
    let header = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(space.half)
        .pl(space.s2h)
        .pr(space.s2)
        .py(space.s2)
        .when(ready && !side.chat, |header| {
            header.child(
                ui::icon_button("add-project", ui::Name::Plus, "Add project", control.md, cx)
                    .on_click(cx.listener(|shell, _, window, cx| shell.add_project(window, cx))),
            )
        })
        .when(side.chat, |header| {
            header.child(
                ui::icon_button("new-chat", ui::Name::Plus, "New chat", control.md, cx)
                    .on_click(cx.listener(|shell, _, _, cx| shell.new_aurora_chat(cx))),
            )
        })
        .child(div().flex_1())
        .children((!side.chat).then(|| {
            reach::reachable(div().id("sort"), color.press)
                .flex()
                .items_center()
                .gap(space.s1)
                .h(control.sm.height)
                .px(space.s1h)
                .rounded(t.radius.sm)
                .text_role(Role::Name, cx)
                .text_color(color.text_subtle)
                .hover(move |style| style.bg(color.hover).text_color(color.text))
                .active(move |style| style.bg(color.press))
                .tooltip(ui::tooltip("Order of projects"))
                .on_click(cx.listener(|shell, _, _, cx| shell.cycle_sort(cx)))
                .child(ui::icon(ui::Name::Sliders).size(theme::icon::SM))
                .child(side.sort.label())
        }))
        .children((!side.chat).then(|| {
            let any_open = side.any_open;
            ui::chevron_button(
                "fold-all",
                any_open,
                if any_open {
                    "Collapse all projects"
                } else {
                    "Expand all projects"
                },
                control.sm,
                cx,
            )
            .on_click(cx.listener(move |shell, _, _, cx| shell.fold_all(!any_open, cx)))
        }))
        .child(
            ui::icon_button(
                "collapse-rail",
                ui::Name::ChevronsLeft,
                "Collapse rail",
                control.md,
                cx,
            )
            .on_click(cx.listener(|shell, _, _, cx| shell.toggle_chats(cx))),
        );

    let extra = Extra {
        renaming: side.renaming,
        projects: side.projects,
        hovered: side.hovered,
    };
    let rows = Rc::new(side.rows);
    let count = rows.len();
    let list = uniform_list(
        "chats",
        count,
        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
            // Every row sits in a box of one height with a hairline of air
            // under it, so a hovered row and the chosen one never join.
            let t = theme::get(cx);
            let (height, air) = (t.control.md.height, t.space.half);
            range
                .map(|ix| {
                    div()
                        .h(height + air)
                        .pb(air)
                        .child(row(ix, &rows[ix], &extra, cx))
                })
                .collect()
        }),
    )
    .track_scroll(side.scroll)
    .flex_1()
    .min_h_0()
    .px(space.s2)
    .pb(space.s3);

    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(side.width)
        .h_full()
        .min_h_0()
        .child(
            div()
                .flex_none()
                .px(space.s2)
                .pt(space.s2)
                .child(side.switcher.clone()),
        )
        .child(header)
        .child(
            div()
                .flex_none()
                .px(space.s2h)
                .pb(space.s2)
                // As wide as the list under it, however wide that is dragged.
                .child(ui::search(side.search).full()),
        )
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(list)
                // The bar says there is more, and can be dragged.
                .child(ui::scroll_bars("chats-bar", side.scroll)),
        )
}

fn row(ix: usize, row: &Row, extra: &Extra, cx: &mut Context<Shell>) -> AnyElement {
    let t = theme::get(cx);
    let (space, color, radius, height) = (t.space, t.color, t.radius, t.control.md.height);
    let medium = t.roles.get(Role::Strong).weight;
    let control = t.control.xs;
    // A heading or a note is nothing to press.
    let base = div().id(("rail-row", ix));
    let base = match row {
        Row::Heading(_) | Row::Note(_) => base,
        _ => reach::reachable(base, color.press),
    };
    let base = base
        .debug_selector(|| format!("rail-row-{ix}"))
        .group("rail-row")
        .flex()
        .items_center()
        .gap(space.s2)
        .w_full()
        .h(height)
        .px(space.s2)
        .rounded(radius.md)
        .text_role(Role::Name, cx);
    let mark = |running: bool, unseen: bool| -> Option<AnyElement> {
        if running {
            Some(Spinner::new().color(color.accent).small().into_any_element())
        } else if unseen {
            Some(
                div()
                    .size(space.s2)
                    .rounded(radius.pill)
                    .bg(color.accent)
                    .into_any_element(),
            )
        } else {
            None
        }
    };

    match row {
        Row::Project {
            root,
            name,
            open,
            running,
            unseen,
            active,
            count,
            age,
            stale,
            pinned,
        } => {
            let ink = if *stale && !*active {
                color.text_subtle
            } else {
                color.text
            };
            let shell = cx.entity();
            let toggle = root.clone();
            let new_in = root.clone();
            let menu_root = root.clone();
            let pin_root = root.clone();
            let is_pinned = *pinned;
            let age: Option<SharedString> = age.clone().map(Into::into);
            let count: SharedString = count.to_string().into();
            let key: SharedString = root.clone().into();
            let over = extra.over(&key);
            // The weight is on the words, not on the row: the row's menu would
            // take it over.
            base.gap(space.s1h)
                .text_color(ink)
                .on_hover(cx.listener(move |shell, hovered: &bool, _, cx| {
                    shell.hover_row(&key, *hovered, cx)
                }))
                .hover(move |style| style.bg(color.hover).text_color(color.text))
                .active(move |style| style.bg(color.press))
                .on_click(cx.listener(move |shell, _, _, cx| shell.fold(&toggle, cx)))
                // No tooltip with the name: a cut one slides on hover, and a
                // tooltip lay over the row's own menu and the next row.
                .child(
                    ui::chevron(SharedString::from(format!("project-arrow-{root}")), *open)
                        .size(theme::icon::SM)
                        .text_color(color.text_subtle),
                )
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .font_weight(medium)
                        .child(self::name(name.clone().into(), over)),
                )
                // A folded row says what is going on inside it.
                .children(mark(*running && !*open, *unseen && !*open))
                // The count, and on hover how long ago it last moved.
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_end()
                        .whitespace_nowrap()
                        .min_w(space.s6)
                        .text_role(Role::Quiet, cx)
                        .font_weight(medium)
                        .text_color(color.text_subtle)
                        .child(age.filter(|_| over.is_some()).unwrap_or(count)),
                )
                // The pin: always there when pinned, on hover otherwise.
                .children((is_pinned || over.is_some()).then(|| {
                    let pin = pin_root.clone();
                    ui::own_press(div().id(("pin-project", ix)))
                        .active(move |style| style.bg(color.press))
                        .debug_selector(|| format!("pin-project-{ix}"))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(control.height)
                        .rounded(radius.sm)
                        .text_color(if is_pinned { color.accent } else { color.text_subtle })
                        .hover(move |style| style.bg(color.hover))
                        .tooltip(ui::tooltip(if is_pinned { "Unpin project" } else { "Pin project" }))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            cx.stop_propagation();
                            shell.toggle_project_pin(&pin, cx);
                        }))
                        .child(ui::icon(ui::Name::Pin).size(theme::icon::MD))
                }))
                // Only while it can be pressed: it takes no room otherwise.
                .children(over.map(|_| {
                    ui::own_press(div().id(("new-here", ix)))
                        .active(move |style| style.bg(color.press))
                        .debug_selector(|| format!("new-here-{ix}"))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(control.height)
                        .rounded(radius.sm)
                        .hover(move |style| style.bg(color.hover))
                        .tooltip(ui::tooltip("New chat here"))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            cx.stop_propagation();
                            shell.new_chat(&new_in, cx);
                        }))
                        .child(ui::icon(ui::Name::Pencil).size(theme::icon::MD))
                }))
                .context_menu(move |m, _, _| {
                    let shell = shell.clone();
                    let new_in = menu_root.clone();
                    let open_at = menu_root.clone();
                    let copy = menu_root.clone();
                    let details = menu_root.clone();
                    let details_shell = shell.clone();
                    let terminal_at = menu_root.clone();
                    let terminal_shell = shell.clone();
                    let explorer_shell = shell.clone();
                    let inside = menu_root.clone();
                    let inside_shell = shell.clone();
                    let pin_shell = shell.clone();
                    let pin_at = menu_root.clone();
                    let pin_words = if is_pinned { "Unpin project" } else { "Pin project" };
                    menu::roomy(m).item(menu::act(ui::Name::Pencil, "New chat here").on_click(move |_, _, cx| {
                        shell.update(cx, |shell, cx| shell.new_chat(&new_in, cx));
                    }))
                    .separator()
                    .item(menu::act(ui::Name::Folder, "Open in File Explorer").on_click(move |_, _, cx| {
                        let opened = crate::desktop::open_folder(std::path::Path::new(&open_at));
                        if let Err(error) = opened {
                            explorer_shell.update(cx, |shell, cx| shell.fail(error, cx));
                        }
                    }))
                    .item(menu::act(ui::Name::Terminal, "Open in integrated terminal").on_click(move |_, window, cx| {
                        inside_shell.update(cx, |shell, cx| {
                            shell.open_project_terminal(&inside, window, cx)
                        });
                    }))
                    .item(menu::act(ui::Name::External, "Open in external terminal").on_click(move |_, _, cx| {
                        let root = terminal_at.clone();
                        terminal_shell.update(cx, |shell, cx| shell.open_terminal(root, cx));
                    }))
                    .separator()
                    .item(menu::act(ui::Name::Pin, pin_words).on_click(move |_, _, cx| {
                        pin_shell.update(cx, |shell, cx| shell.toggle_project_pin(&pin_at, cx));
                    }))
                    .item(menu::act(ui::Name::Info, "Project details").on_click(move |_, window, cx| {
                        details_shell.update(cx, |shell, cx| {
                            shell.show_project_details(&details, window, cx)
                        });
                    }))
                    .item(menu::act(ui::Name::Copy, "Copy folder path").on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                    }))
                })
                .into_any_element()
        }
        Row::Chat {
            id,
            title,
            running,
            unseen,
            active,
            age: _,
            pinned,
        } => {
            // Share one fixed slot so a status change never shifts the title.
            let state = div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(theme::icon::LG)
                .child(mark(*running, *unseen).unwrap_or_else(|| {
                    div()
                        .debug_selector(|| format!("chat-icon-{ix}"))
                        .flex()
                        .text_color(if *active { color.text } else { color.text_subtle })
                        .child(ui::icon(ui::Name::Message).size(theme::icon::LG))
                        .into_any_element()
                }));
            if let Some((_, input)) = extra.renaming.as_ref().filter(|(r, _)| r == id) {
                return base
                    .child(state)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            // As today: a click anywhere else saves the name (a
                            // click on a row keeps the keyboard in the field,
                            // so `Blur` alone does not do it).
                            .on_mouse_down_out(
                                cx.listener(|shell, _, _, cx| shell.leave_rename(cx)),
                            )
                            .child(ui::field(input)),
                    )
                    .into_any_element();
            }
            let open = id.clone();
            let pin_id = id.clone();
            let is_pinned = *pinned;
            let shell = cx.entity();
            let items = ChatMenu {
                id: id.clone(),
                title: title.clone(),
                pinned: is_pinned,
                unread: *unseen,
                projects: extra.projects.clone(),
            };
            let key: SharedString = id.clone().into();
            let over = extra.over(&key);
            // Unchosen rows one step quieter; the chosen one in full.
            base.text_color(if *active { color.text } else { color.text_row })
                .hover(move |style| style.bg(color.hover))
                .active(move |style| style.bg(color.press))
                .when(*active, |row| row.bg(color.selected))
                .on_click(cx.listener(move |shell, _, _, cx| shell.open_chat(&open, cx)))
                .on_hover(cx.listener(move |shell, hovered: &bool, _, cx| {
                    shell.hover_row(&key, *hovered, cx)
                }))
                .child(state)
                .child(
                    div()
                        .id(("title", ix))
                        .debug_selector(|| format!("title-{ix}"))
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .child(self::name(title.clone().into(), over)),
                )
                // The pin: always there when pinned, on hover otherwise.
                .children((is_pinned || over.is_some()).then(|| {
                    ui::own_press(div().id(("pin", ix)))
                        .active(move |style| style.bg(color.press))
                        .debug_selector(|| format!("pin-{ix}"))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(control.height)
                        .rounded(radius.sm)
                        .text_color(if is_pinned {
                            color.accent
                        } else {
                            color.text_subtle
                        })
                        .hover(move |style| style.bg(color.hover))
                        .tooltip(ui::tooltip(if is_pinned { "Unpin chat" } else { "Pin chat" }))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            cx.stop_propagation();
                            shell.set_pinned(&pin_id, !is_pinned, cx);
                        }))
                        .child(ui::icon(ui::Name::Pin).size(theme::icon::MD))
                }))
                .context_menu(move |m, window, cx| items.build(m, &shell, window, cx))
                .into_any_element()
        }
        Row::Heading(text) => base
            .text_role(Role::Label, cx)
            .text_color(color.text_subtle)
            .child(*text)
            .into_any_element(),
        Row::More { root, hidden } => {
            let root = root.clone();
            let label: SharedString = if *hidden > 0 {
                format!("Show {hidden} more").into()
            } else {
                "Show less".into()
            };
            base.pl(space.s6)
                .text_role(Role::Name, cx)
                .text_color(color.text_subtle)
                .hover(move |style| style.text_color(color.text))
                .active(move |style| style.bg(color.press))
                .on_click(cx.listener(move |shell, _, _, cx| shell.grow(&root, cx)))
                .child(label)
                .into_any_element()
        }
        Row::DayGroup { id, label, open } => {
            let id = *id;
            base.gap(space.s1h)
                .text_role(Role::Label, cx)
                .text_color(color.text_subtle)
                .hover(move |style| style.bg(color.hover).text_color(color.text))
                .active(move |style| style.bg(color.press))
                .on_click(cx.listener(move |shell, _, _, cx| shell.fold_day(id, cx)))
                .child(
                    ui::chevron(SharedString::from(format!("day-arrow-{id}")), *open)
                        .size(theme::icon::SM),
                )
                .child(*label)
                .into_any_element()
        }
        Row::Note(text) => base
            .pl(space.s6)
            .text_role(Role::Help, cx)
            .text_color(color.text_subtle)
            .child(*text)
            .into_any_element(),
        Row::ArchivedHeading { count, open } => archive_rows::heading(ix, *count, *open, cx),
        Row::Archived {
            id,
            title,
            note,
            active,
        } => archive_rows::row(ix, id, title, note, *active, cx),
    }
}
