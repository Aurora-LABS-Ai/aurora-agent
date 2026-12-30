use gpui_kit::component::Icon;

use crate::Name;

/// One of Aurora's icons. It draws in the text colour; give it a size from the
/// theme (`.size(theme::icon::LG)`).
pub fn icon(name: Name) -> Icon {
    Icon::empty().path(name.path())
}
