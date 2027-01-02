//! The chat transcript of the native window.
//!
//! `TranscriptView` draws a saved chat and follows the engine's events. It must
//! sit inside a `gpui_kit::component::Root` (selection and copy come from it),
//! after `gpui_kit::init` and `aurora_theme::init`, with the Kit's assets
//! registered (`application().with_assets(gpui_kit::assets::Assets)`).

pub mod ansi;
mod chat;
mod copy;
mod headroom;
pub mod diff;
mod document;
mod edit;
mod file_names;
mod glide;
mod inline;
mod links;
mod made;
mod markdown;
mod mentions;
mod motion;
mod notes;
mod pictures;
mod pills;
mod prompts;
mod reveal;
mod selected;
mod table;
mod view;
mod work_log;

pub use prompts::{PromptAnswer, PromptDock};
pub use work_log::header::tool_title;
pub use work_log::mcp::McpServer;
pub use work_log::runs::RunState;
pub use mentions::Chip;
pub use file_names::set_chat_files;
pub use links::set_chat_link_project;
pub use selected::Selected;
pub use view::{tell_runs, use_saved_options, LastReply, Options, TextPace, TranscriptEvent, TranscriptView, Waiting, WaitingAsk, GLIDE_MS};
