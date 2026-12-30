//! What a page tells the window, and what the window has to answer.
use std::path::PathBuf;

/// The pointer the page asks for, in the window's own words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Arrow,
    Hand,
    Text,
    Crosshair,
    Grab,
    Grabbing,
    NotAllowed,
    ResizeSides,
    ResizeUpDown,
    ResizeCorner,
    ResizeOtherCorner,
}

/// A right-click: what was under the pointer.
#[derive(Clone, Debug)]
pub struct Menu {
    /// Layout pixels from the page's top left.
    pub x: i32,
    pub y: i32,
    pub link: String,
    pub selection: String,
    pub editable: bool,
}

#[derive(Clone, Debug)]
pub enum PageEvent {
    Address(String),
    Title(String),
    Loading { loading: bool, back: bool, forward: bool },
    /// A page that could not be loaded, with Chromium's reason.
    LoadError { url: String, reason: String },
    Cursor(Cursor),
    ContextMenu(Menu),
    /// Answer with [`super::Page::answer_files`].
    FileDialog { id: u64, many: bool, folder: bool },
    /// The page asked for a new window or tab. Nothing was opened.
    NewWindow(String),
    /// Nothing is saved until [`super::Page::answer_download`].
    Download { id: u64, name: String, url: String },
    Downloaded { path: PathBuf, complete: bool },
    /// An element was clicked while inspecting: today's `PickedElement`.
    Picked(serde_json::Value),
    /// Escape on the page turned the inspector off.
    InspectEnded,
    /// The page gave up the keyboard (Tab past its last field).
    LeaveFocus { forward: bool },
    /// Where the text being composed is, for the input method's window.
    Caret { x: i32, y: i32, height: i32 },
}
