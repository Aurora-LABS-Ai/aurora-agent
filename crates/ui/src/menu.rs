//! Menus: the Kit's, which handle the keyboard, submenus and closing, and draw
//! in the theme's popover colours. Every area takes them from here.
//!
//! ```ignore
//! use aurora_ui::menu::{self, DropdownMenu as _};
//! button.dropdown_menu(|m, _, _| {
//!     menu::roomy(m)
//!         .item(menu::act(Name::Pencil, "Rename").on_click(..))
//!         .separator()
//!         .item(menu::danger_item("Delete…").on_click(..))
//! })
//! ```
//!
//! What makes a menu here: a row that does something has an icon, a step quieter
//! than its words, so the words line up; rows stand in groups (what opens, what
//! changes, what copies); its key is on the right where it has one; what destroys
//! is last, red. A list to choose from (models, sizes) has ticks and no icons.
//!
//! A right-click menu is `ContextMenuExt::context_menu` on the row (also opens
//! with Shift+F10).

use aurora_theme as theme;
use gpui_kit::component::Icon;
pub use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::{SharedString, Styled as _};

use crate::Name;

/// Quieter than the words beside it, in the row's own colour, so that it turns
/// with it under the pointer and is red on a row that destroys.
const ICON_INK: f32 = 0.62;

/// One of Aurora's icons, for a Kit part that wants its `Icon`.
pub fn icon(name: Name) -> Icon {
    Icon::empty().path(name.path())
}

/// The icon of a menu row.
pub fn mark(name: Name) -> Icon {
    icon(name)
        .size(theme::icon::LG)
        .opacity(ICON_INK)
        .mr(theme::icon::SM / 2.)
}

/// A choice in a list, or a line that says something. A row that does something
/// is [`act`].
pub fn item(label: impl Into<SharedString>) -> PopupMenuItem {
    PopupMenuItem::new(label)
}

/// A row that does something.
pub fn act(name: Name, label: impl Into<SharedString>) -> PopupMenuItem {
    PopupMenuItem::new(label).icon(mark(name))
}

/// A row that destroys something: red. Put it last.
pub fn danger_item(label: impl Into<SharedString>) -> PopupMenuItem {
    PopupMenuItem::new(label).icon(mark(Name::Trash)).danger()
}

/// One width for menus of rows that do things: never as narrow as its longest
/// word, so keys and arrows have a place of their own on the right.
pub fn roomy(menu: PopupMenu) -> PopupMenu {
    menu.min_w(theme::MENU_WIDTH * 0.9)
}
