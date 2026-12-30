//! The right-click menu: Aurora's own, at the pointer, in place of Chromium's.
use super::Surface;
use crate::engine::{Menu, Page, PageEvent};
use aurora_ui::{menu as ui_menu, Name};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::*;

pub(super) struct Open {
    at: Point<Pixels>,
    menu: Entity<PopupMenu>,
    /// The words of the rows, in order, for tests.
    pub rows: Vec<&'static str>,
    _closed: Subscription,
}

impl Open {
    pub fn element(&self) -> impl IntoElement {
        deferred(anchored().position(self.at).snap_to_window().child(self.menu.clone())).with_priority(2)
    }
}

fn rows(asked: &Menu, plain: bool) -> Vec<&'static str> {
    let mut rows = if plain { Vec::new() } else { vec!["Back", "Forward", "Reload"] };
    if !plain && !asked.link.is_empty() {
        rows.extend(["Open link", "Copy link address"]);
    }
    if asked.editable {
        rows.extend(["Cut", "Copy", "Paste", "Select all"]);
    } else if !asked.selection.is_empty() {
        rows.extend(["Copy", "Select all"]);
    }
    rows
}

/// A row's icon, and whether a group of the menu begins with it.
fn mark(row: &str) -> (Name, bool) {
    match row {
        "Back" => (Name::ArrowLeft, false),
        "Forward" => (Name::ChevronRight, false),
        "Reload" => (Name::Retry, false),
        "Open link" => (Name::External, true),
        "Copy link address" => (Name::At, false),
        "Cut" => (Name::Cut, true),
        "Copy" => (Name::Copy, false),
        "Paste" => (Name::Paste, false),
        _ => (Name::SelectAll, false),
    }
}

fn choose(page: &Page, surface: &WeakEntity<Surface>, row: &str, link: &str, cx: &mut App) {
    match row {
        "Back" => page.back(),
        "Forward" => page.forward(),
        "Reload" => page.reload(false),
        "Open link" => {
            let link = link.to_owned();
            let _ = surface.update(cx, |_, cx| cx.emit(PageEvent::NewWindow(link)));
        }
        "Copy link address" => cx.write_to_clipboard(ClipboardItem::new_string(link.to_owned())),
        "Cut" => page.cut(),
        "Copy" => page.copy(),
        "Paste" => page.paste(),
        "Select all" => page.select_all(),
        _ => {}
    }
}

impl Surface {
    pub(super) fn open_menu(&mut self, asked: Menu, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.window_point(asked.x, asked.y);
        let words = rows(&asked, self.plain);
        if words.is_empty() {
            return;
        }
        let (page, surface, link, list) = (self.page.clone(), cx.weak_entity(), asked.link.clone(), words.clone());
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            let mut menu = ui_menu::roomy(menu);
            for (at, row) in list.iter().enumerate() {
                let (page, surface, link, row) = (page.clone(), surface.clone(), link.clone(), *row);
                let (icon, first) = mark(row);
                // A group begins, unless the menu does. "Copy" leads its group
                // where there is nothing to cut.
                if at > 0 && (first || (row == "Copy" && list[at - 1] != "Cut")) {
                    menu = menu.separator();
                }
                menu = menu.item(ui_menu::act(icon, row).on_click(move |_, _, cx| choose(&page, &surface, row, &link, cx)));
            }
            menu
        });
        let closed = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, window, cx| {
            this.menu = None;
            this.focus.focus(window, cx);
            cx.notify();
        });
        menu.focus_handle(cx).focus(window, cx);
        self.menu = Some(Open { at, menu, rows: words, _closed: closed });
        cx.notify();
    }

    /// The open menu's rows.
    pub fn menu_rows(&self) -> Vec<&'static str> {
        self.menu.as_ref().map(|open| open.rows.clone()).unwrap_or_default()
    }
}
