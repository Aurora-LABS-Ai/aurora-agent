//! The Archived heading and its rows at the bottom of the chat list, and the
//! menu of an archived chat.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use aurora_ui::menu::{self, ContextMenuExt as _};
use gpui_kit::{
    div, prelude::FluentBuilder as _, AnyElement, ClipboardItem, Context,
    InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _,
};

use crate::{reach, shell::Shell};

pub fn heading(ix: usize, count: usize, open: bool, cx: &mut Context<Shell>) -> AnyElement {
    let t = theme::get(cx);
    let (space, color, radius) = (t.space, t.color, t.radius);
    reach::reachable(div().id(("archived-heading", ix)), color.press)
        .flex()
        .items_center()
        .gap(space.s1h)
        .w_full()
        .h(t.control.md.height)
        .px(space.s2)
        .rounded(radius.md)
        .text_role(Role::Name, cx)
        .text_color(color.text_muted)
        .hover(move |style| style.bg(color.hover).text_color(color.text))
        .active(move |style| style.bg(color.press))
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.rail.archived_open = !shell.rail.archived_open;
            cx.notify();
        }))
        .child(ui::chevron("archived-arrow", open).size(theme::icon::SM))
        .child(ui::icon(ui::Name::Archive).size(theme::icon::MD))
        .child(div().flex_1().child("Archived"))
        .child(div().text_role(Role::Quiet, cx).text_color(color.text_subtle).child(count.to_string()))
        .into_any_element()
}

pub fn row(
    ix: usize,
    id: &str,
    title: &str,
    note: &str,
    active: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let t = theme::get(cx);
    let (space, color, radius) = (t.space, t.color, t.radius);
    let shell = cx.entity();
    let (open_id, menu_id, name) = (id.to_string(), id.to_string(), title.to_string());
    reach::reachable(div().id(("archived-row", ix)), color.press)
        .flex()
        .items_center()
        .gap(space.s2)
        .w_full()
        .h(t.control.md.height)
        .pl(space.s6)
        .pr(space.s2)
        .rounded(radius.md)
        .text_role(Role::Name, cx)
        .text_color(color.text_muted)
        .hover(move |style| style.bg(color.hover).text_color(color.text))
        .active(move |style| style.bg(color.press))
        .when(active, |row| row.bg(color.selected).text_color(color.text))
        .on_click(cx.listener(move |shell, _, _, cx| shell.open_chat(&open_id, cx)))
        .tooltip(ui::tooltip(format!("{title} · {note}")))
        .child(div().flex_1().min_w_0().truncate().child(title.to_string()))
        .child(
            div()
                .flex_none()
                .max_w(theme::MENU_WIDTH * 0.6)
                .truncate()
                .text_role(Role::Quiet, cx)
                .text_color(color.text_subtle)
                .child(note.to_string()),
        )
        .context_menu(move |menu_in, _, _| {
            let id = menu_id.clone();
            // One clickable row that hands the chat's id to the shell.
            let act = |icon: ui::Name, label: &str, run: fn(&mut Shell, &str, &mut Context<Shell>)| {
                let (shell, id) = (shell.clone(), id.clone());
                menu::act(icon, label.to_string()).on_click(move |_, _, cx| {
                    shell.update(cx, |shell, cx| run(shell, &id, cx));
                })
            };
            let delete = {
                let (shell, id, name) = (shell.clone(), id.clone(), name.clone());
                menu::danger_item("Delete permanently…").on_click(move |_, window, cx| {
                    shell.update(cx, |shell, cx| {
                        shell.ask_delete(id.clone(), name.clone(), window, cx)
                    });
                })
            };
            let copy_id = {
                let id = id.clone();
                menu::act(ui::Name::At, "Copy chat id").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(id.clone()));
                })
            };
            menu::roomy(menu_in)
                .item(act(ui::Name::Message, "Open chat", |shell, id, cx| shell.open_chat(id, cx)))
                .item(act(ui::Name::Reset, "Restore chat", |shell, id, cx| shell.set_archived(id, false, cx)))
                .separator()
                .item(act(ui::Name::Duplicate, "Duplicate chat", |shell, id, cx| shell.duplicate_chat(id, cx)))
                .item(act(ui::Name::Copy, "Copy chat as Markdown", |shell, id, cx| shell.copy_markdown(id, cx)))
                .item(copy_id)
                .separator()
                .item(delete)
        })
        .into_any_element()
}
