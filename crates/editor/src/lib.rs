//! Aurora's code editor, shown as file tabs in the right side panel.
//!
//! The app calls [`init`] once, gives its host through [`WithDisk`], and
//! registers a [`PanelEditor`] as the panel's file editor. [`editors`] holds
//! every open file.

mod apply;
mod brackets;
mod changes;
mod disk;
mod document;
mod files;
mod folds;
mod format;
mod highlight;
mod occurrence;
mod partial;
mod pane;
#[cfg(feature = "panel")]
mod panel;
mod paths;
mod store;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_agent;
#[cfg(test)]
mod tests_auto;
#[cfg(test)]
mod tests_editing;
#[cfg(all(test, feature = "panel"))]
mod tests_panel;
#[cfg(test)]
mod tests_saving;

use gpui_kit::*;

pub use disk::WithDisk;
pub use document::{Content, Document, DocumentEvent, Place, Problem};
pub use pane::Pane;
#[cfg(feature = "panel")]
pub use panel::PanelEditor;
pub use store::{editors, request_close, AutoSave, Editors, EditorsEvent};

actions!(
    aurora_editor,
    [Save, SaveAll, GoToLine, ToggleWrap, SelectNext]
);

pub(crate) const CONTEXT: &str = "AuroraEditor";

/// Once per app, after `gpui_kit::init`.
pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-s", Save, Some(CONTEXT)),
        KeyBinding::new("ctrl-alt-s", SaveAll, Some(CONTEXT)),
        KeyBinding::new("ctrl-g", GoToLine, Some(CONTEXT)),
        KeyBinding::new("alt-z", ToggleWrap, Some(CONTEXT)),
        KeyBinding::new("ctrl-d", SelectNext, Some(CONTEXT)),
    ]);
}
