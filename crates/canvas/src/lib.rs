//! The Canvas: what a chat made, as a list, as a tab per document, and inside
//! a reply. The package knows nothing of the side panel; the window wires
//! [`page`], [`document_page`], [`set_chat`] and [`on_open`] (READY.md).

mod body;
mod collection;
mod document;
mod inline;
mod live;
mod model;
mod plan;
mod report;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use aurora_host::Host;
use gpui_kit::*;

pub use collection::Canvas;
pub use document::Document;
pub use inline::InlineDocument;
pub use live::{set_live_page, Page};
pub use model::Kind;

/// What cannot be drawn of a text document's layout parts, in the words the
/// document itself shows under them. Empty when all of it is drawn.
pub fn problems(markdown: &str) -> Vec<String> {
    use aurora_reply_layout::{lang, parse_fence, parse_ui, split};
    split::split(markdown)
        .into_iter()
        .flat_map(|part| match part {
            split::Segment::Markdown(_) => Vec::new(),
            split::Segment::Layout { language, source, closed } if language == lang::LANGUAGE => {
                parse_ui(&source, closed, &HashMap::new()).problems
            }
            split::Segment::Layout { language, source, closed } => {
                parse_fence(&language, &source, closed).map(|block| block.problems).unwrap_or_default()
            }
        })
        .collect()
}

/// A document somebody asked to open.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenDocument {
    pub chat: String,
    pub artifact: String,
    pub title: String,
}

type Opener = Rc<dyn Fn(OpenDocument, &mut Window, &mut App)>;

/// What every Canvas view in the window shares.
#[derive(Default)]
pub(crate) struct Shared {
    pub chat: Option<String>,
    /// Counts up when the window knows something was made.
    pub changes: u64,
    pub open: Option<Opener>,
    /// The open project's folder, for its plan.
    pub project: Option<String>,
    /// Chats with a turn running.
    pub running: Vec<String>,
    /// Versions picked, by (chat, document).
    pub picks: HashMap<(String, String), String>,
}

impl Global for Shared {}

/// Whether a value differs from the shared one. Asking must not itself wake
/// every Canvas view: the window calls these setters on every event of a reply.
fn differs(cx: &mut App, same: impl FnOnce(&Shared) -> bool) -> bool {
    !cx.try_global::<Shared>().is_some_and(same)
}

/// The chat whose documents the Canvas tab lists.
pub fn set_chat(chat: Option<String>, cx: &mut App) {
    if differs(cx, |shared| shared.chat == chat) {
        cx.default_global::<Shared>().chat = chat;
    }
}

/// The open project's folder (`None` in Chat): its plan shows on the Canvas.
pub fn set_project(root: Option<String>, cx: &mut App) {
    if differs(cx, |shared| shared.project == root) {
        cx.default_global::<Shared>().project = root;
    }
}

/// The chats with a turn running, so a plan step reads "Running" or "Paused".
pub fn set_running(chats: Vec<String>, cx: &mut App) {
    if differs(cx, |shared| shared.running == chats) {
        cx.default_global::<Shared>().running = chats;
    }
}

/// Something was written to a chat's Canvas: read it again.
pub fn changed(cx: &mut App) {
    cx.default_global::<Shared>();
    cx.global_mut::<Shared>().changes += 1;
}

/// How the window opens a document in its own tab. Without it a row opens the
/// document inside the Canvas tab, with a way back.
pub fn on_open(open: impl Fn(OpenDocument, &mut Window, &mut App) + 'static, cx: &mut App) {
    cx.default_global::<Shared>().open = Some(Rc::new(open));
}

/// The Canvas tab: everything the open chat made.
pub fn page(host: Arc<dyn Host>, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| Canvas::new(host, window, cx)).into()
}

/// One document as its own tab.
pub fn document_page(
    host: Arc<dyn Host>,
    chat: String,
    artifact: String,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    cx.new(|cx| Document::new(host, chat, artifact, window, cx))
        .into()
}
