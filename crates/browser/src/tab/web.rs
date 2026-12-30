//! What the tab needs from a browser. Chromium drawn off-screen is one
//! implementation (`cef.rs`); a WebView2 child window could be another.
use super::devices::Device;
use gpui_kit::*;

#[derive(Clone, Debug)]
pub enum WebEvent {
    Address(String),
    Title(String),
    Loading { loading: bool, back: bool, forward: bool },
    Failed { url: String, reason: String },
    NewWindow(String),
    /// An element was picked with the inspector.
    Picked(serde_json::Value),
    /// The page turned the inspector off (Escape).
    InspectEnded,
}

/// What the agent's pointer over the page does next.
#[derive(Clone, Debug, PartialEq)]
pub enum HandAct {
    Go { to: (f32, f32), press: bool, takes: std::time::Duration, words: String },
    Say { words: String, shape: crate::surface::hand::Shape },
    /// The turn is over, or it is the person's now.
    Leave,
}

pub trait Web: 'static {
    /// Draw the agent's pointer over the page. A page that is a window of its own
    /// has nothing over it.
    fn hand(&self, _act: HandAct, _cx: &mut App) {}
    /// The element that shows the page. It fills what it is given.
    fn view(&self) -> AnyView;
    fn navigate(&self, url: &str);
    /// Give the page the keyboard.
    fn focus(&self, window: &mut Window, cx: &mut App);
    fn back(&self);
    fn forward(&self);
    fn reload(&self);
    fn stop(&self);
    /// Render the page at a device's size and tell it it is that device, or
    /// with `None` at the panel's size again. `corner` rounds the picture.
    fn show_as(&self, device: Option<&Device>, corner: Pixels, cx: &mut App);
    /// The room the tab has for the page, at the screen's scale: what a page
    /// goes back to when a device or a size is given back.
    fn room(&self, _width: i32, _height: i32, _scale: f32) {}
    /// Turn element picking on or off, outlined in `accent`.
    fn inspect(&self, on: bool, accent: Hsla, on_accent: Hsla, cx: &mut App);
    /// The colour a device's status bar takes from the page; `None` when the
    /// page cannot say.
    fn status_color(&self, _cx: &mut App) -> Task<Option<[u8; 3]>> {
        Task::ready(None)
    }
    fn zoom(&self, factor: f64);
    fn find(&self, text: &str, forward: bool, again: bool);
    fn stop_find(&self);
    /// A PNG of the page as it is now.
    fn screenshot(&self, cx: &mut App) -> Task<Result<Vec<u8>, String>>;
    /// Something of Aurora's is drawn over the page. A native child window has
    /// to hide then; a drawn page needs nothing.
    fn set_covered(&self, _covered: bool) {}
    /// Report what the page does, for as long as the subscription is held.
    fn watch(&self, on: Box<dyn Fn(&WebEvent, &mut App)>, cx: &mut App) -> Subscription;
}
