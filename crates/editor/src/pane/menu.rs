//! The text's right-click menu, drawn like every other menu in the window.
//! The Kit's own is a Windows menu with rows that do nothing here.

use aurora_ui::menu::{self, ContextMenuExt as _};
use aurora_ui::Name;
use gpui_kit::component::input::{Cut, Copy, EditorState, Paste, Redo, SelectAll, Undo};
use gpui_kit::*;

pub(super) fn around(
    editor: Entity<EditorState>,
    readonly: bool,
    body: AnyElement,
) -> AnyElement {
    div()
        .id("text")
        .size_full()
        .child(body)
        .context_menu(move |popup, _, cx| {
            let selected = !editor.read(cx).selected_range().is_empty();
            let item = |icon: Name, label: &'static str, on: bool, action: Box<dyn Action>| {
                let editor = editor.clone();
                menu::act(icon, label)
                    .disabled(!on)
                    // Its key, on the right.
                    .action(action.boxed_clone())
                    .on_click(move |_, window, cx| {
                        editor.update(cx, |state, cx| state.focus(window, cx));
                        window.dispatch_action(action.boxed_clone(), cx);
                    })
            };
            menu::roomy(popup)
                .item(item(Name::Cut, "Cut", selected && !readonly, Box::new(Cut)))
                .item(item(Name::Copy, "Copy", selected, Box::new(Copy)))
                .item(item(Name::Paste, "Paste", !readonly, Box::new(Paste)))
                .item(item(Name::SelectAll, "Select all", true, Box::new(SelectAll)))
                .separator()
                .item(item(Name::Undo, "Undo", !readonly, Box::new(Undo)))
                .item(item(Name::Redo, "Redo", !readonly, Box::new(Redo)))
        })
        .into_any_element()
}
