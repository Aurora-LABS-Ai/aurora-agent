//! The operations on delegated work, once, for every door.
//!
//! Work reaches Aurora through two doors today: the `aurora` command
//! ([`super::run`]) and the MCP server ([`super::mcp`]). Both used to carry
//! their own copy of "resolve the model, write the request, read the run".
//! This module is the one copy. A door parses its own input (argv or a JSON
//! tool call), calls an operation here, and renders the answer its own way.
//!
//! | operation | what it answers |
//! |---|---|
//! | [`dispatch`] | send a task, and what Aurora did with it (started, waiting, joined the running turn, refused) |
//! | [`progress`] | how far along a task is, in one small answer; [`progress::wait`] blocks until it ends or asks |
//! | [`events`] | every task's state changes as they happen, one JSON line each (`aurora events`) |
//! | [`question`] | the question a task is waiting on, and answering it |
//! | [`changes`] | the files a task's own edits changed |
//! | [`deliverables`] | a finished task's whole answer and Canvas documents, written out as files |
//! | [`followup`] | a turn the person starts in a task's conversation, recorded as a task that follows it |
//! | [`transcript`] | reading a task's record, and keeping tool results in it readable |
//! | [`sender`] | telling the model who wrote a delegated message |
//!
//! Nothing here needs the window or Tauri: it is files under
//! [`crate::paths::cli_tasks_dir`], so it builds without the `desktop`
//! feature and runs inside the short-lived `aurora` process. The running
//! app's half (claiming, routing a busy conversation, handing an answer to
//! the waiting tool call) is [`super::watcher`].

pub mod changes;
pub mod deliverables;
pub mod dispatch;
pub mod events;
pub mod followup;
pub mod progress;
pub mod question;
pub mod sender;
pub mod transcript;
