//! The shared parts of the native window, so no area draws its own: Aurora's
//! icons, buttons, menus, form controls, settings rows, dialogs and toasts.
//! Behaviour is gpui-kit's, looks are `aurora-theme`'s.
//!
//! An app registers the assets once: `application().with_assets(aurora_ui::Assets)`.
//! Dialogs and toasts need the window opened with `gpui_kit::open_window`.

mod assets;
mod band;
pub mod brand;
mod button;
mod check;
mod dialog;
mod drag;
mod edge;
mod field;
mod file_icons;
pub use file_icons::{
    drawn as file_picture, file_icon, folder_icon, icon_pack, icon_packs_read, picture_of,
    set_custom_icon_packs, set_icon_folder, set_icon_log, set_icon_pack, FileIcon, IconPack,
    IconPackList, Picture as IconPicture,
};
mod chevron;
pub use chevron::{chevron, Chevron};
mod icon;
mod jump;
mod label;
mod link;
pub mod menu;
mod names;
mod clip;
mod floating;
mod picture;
pub mod silk;
mod reply;
mod scroll_row;
mod scrollbar;
mod nav;
mod section;
mod send;
mod segmented;
mod select;
mod slider;
mod dots;
mod pill;
mod status;
mod switch;
mod tables;
mod tabs;
mod tool_icons;
mod tooltip;

pub use tool_icons::{set_tool_icons, tool_icons, tool_mark, ToolIconSet, ToolMark};

pub use assets::Assets;
pub use band::band;
/// For `.disabled(true)` on a button.
pub use gpui_kit::component::Disableable;
mod press;
pub use button::{
    button, chevron_button, disclosure_button, icon_button, icon_button_of, ButtonKind,
};
pub use press::own_press;
pub use check::{radios, tick_box, Radios, TickBox};
pub use dialog::{confirm, toast, Confirm};
pub use dots::dots;
pub use pill::{element_tooltip, pill, pill_with, tag_colors};
pub use picture::{picture_backdrop, picture_frame, show_picture};
pub use drag::{DragPaths, DragPreview};
pub use edge::{drag_edge, CardSide};
pub use field::{
    field, number, password, search, text_area, Field, InputEvent, InputState, TextareaState,
};
pub use icon::icon;
pub use jump::jump_to_end;
pub use label::{label, path_words};
pub use link::{
    is_video, link_hint, link_project, link_target, on_open_file, open_link, open_link_from, open_video, set_link_project, LinkTarget,
};
pub use names::Name;
pub use reply::{reply_style, CODE_BLOCK};
pub use floating::{floating, floating_part, Floating, FloatingPart};
pub use nav::nav_item;
pub use scroll_row::{scroll_row, scroll_row_room, ScrollRow};
pub use scrollbar::{
    scroll_bars, scroll_gutter, scroll_list, with_scroll_bars, ScrollBars, ScrollList, ScrollPlace,
};
pub use section::{card, row, section, Row, Section};
pub use send::{round_button, send_box, send_button};
pub use segmented::{segmented, Segmented};
pub use select::{select, select_state, Choice, Choices, Dropdown, SelectEvent, SelectState};
pub use slider::{slider, SliderEvent, SliderState, SliderValue, ValueSlider};
pub use status::{badge, empty_state, inline_error, progress, Tone};
pub use switch::{switch, Toggle};
pub use tables::open_tables;
pub use tabs::{tabs, TabStrip};
pub use tooltip::{quiet_after_press, tooltip, tooltip_lines, tooltip_view};
mod wordmark;
pub use wordmark::Wordmark;
