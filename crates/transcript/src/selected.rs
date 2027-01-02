//! The right-click menu of selected words: copy them, or take them into the
//! message box. With nothing selected there is no menu.

use std::rc::Rc;

use aurora_ui::menu::{self, PopupMenu};
use aurora_ui::Name;
use gpui_kit::base::TextSelection;
use gpui_kit::component::input::Copy;
use gpui_kit::{App, ClipboardItem, Window};

/// Selected words on their way to the message box.
#[derive(Clone, Debug, PartialEq)]
pub enum Selected {
    /// As they are, where the caret is.
    Words(String),
    /// Marked as something that was said.
    Quote(String),
}

/// What takes them there.
pub(crate) type Take = dyn Fn(Selected, &mut Window, &mut App);

pub(crate) fn build(
    popup: PopupMenu,
    take: Option<Rc<Take>>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    // Read now: the press on a row of the menu may end the selection.
    let words = TextSelection::selected_text(window, cx);
    if words.trim().is_empty() {
        return popup;
    }
    let copied = words.clone();
    let popup = menu::roomy(popup).item(
        menu::act(Name::Copy, "Copy")
            // Its key, on the right.
            .action(Box::new(Copy))
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            }),
    );
    let Some(take) = take else { return popup };
    let row = |icon: Name, label: &'static str, selected: Selected| {
        let take = take.clone();
        menu::act(icon, label).on_click(move |_, window, cx| {
            let (take, selected) = (take.clone(), selected.clone());
            // After the closing menu has given the keyboard back, so that the
            // message box keeps it.
            window.defer(cx, move |window, cx| {
                TextSelection::clear(window, cx);
                take(selected, window, cx);
            });
        })
    };
    popup
        .separator()
        .item(row(Name::Message, "Add to message", Selected::Words(words.clone())))
        .item(row(Name::Reply, "Add as quote", Selected::Quote(words)))
}
