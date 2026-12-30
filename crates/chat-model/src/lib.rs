//! The plain types that cross the border between the engine link and the window.
//! No GPUI and no engine in here. Changes are additions only.

use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub root: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToolStatus {
    Running,
    Done,
    Failed,
}

/// Everything about one tool call, for its card. The long texts are shared,
/// so cloning an item does not copy them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolCall {
    /// The tool's own name (`file_edit`), behind the row's label.
    pub tool: String,
    /// The arguments as JSON text; incomplete while `args_complete` is false.
    pub args: Arc<str>,
    pub args_complete: bool,
    /// What a running command has printed so far (live only).
    pub output: Arc<str>,
    pub result: Option<Arc<str>>,
    /// The error text when the call failed.
    pub error: Option<Arc<str>>,
    /// Unix milliseconds. Not saved by the engine: `None` on a reopened chat.
    pub started_ms: Option<i64>,
    pub ended_ms: Option<i64>,
    /// For a file change, when the engine says.
    pub lines_added: Option<u32>,
    pub lines_removed: Option<u32>,
}

/// Something in a turn that is not a call, a thought or words.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventKind {
    BackgroundEnded,
    AgentReport,
    Notice,
    Compaction,
}

/// A picture sent with a message. The bytes are the encoded file (as the
/// model got it), shared and never decoded here: decode what is on screen.
/// `width` and `height` are 0 and `data` empty when the saved chat no longer
/// holds the bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub media_type: String,
    pub width: u32,
    pub height: u32,
    pub data: Arc<[u8]>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// What the person wrote. On the message that starts a turn, `started_at`
    /// is when, and `ended_at` when the turn ended (both epoch ms). A message
    /// sent during a turn has only `started_at`, live, and neither reopened.
    /// `text` is the person's words only; `pictures` what they sent with them.
    User {
        id: String,
        text: String,
        started_at: Option<i64>,
        ended_at: Option<i64>,
        pictures: Vec<Picture>,
    },
    Assistant { id: String, markdown: String },
    /// `started_at` is not saved by the engine: `None` on a reopened chat.
    Thinking { id: String, text: String, started_at: Option<i64>, duration_ms: Option<u64> },
    Tool { id: String, name: String, summary: String, status: ToolStatus, call: Arc<ToolCall> },
    Event { id: String, kind: EventKind, title: String, text: Arc<str> },
    /// One request to the model, after what it wrote. `events`: how many of
    /// the turn's items (thought, words, calls, events) came before it ended.
    Request { id: String, events: u32, output_tokens: u32, ms: Option<u64>, estimated: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transcript {
    pub chat_id: String,
    pub title: String,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuestionOption {
    pub id: String,
    pub label: String,
}

/// One multiple-choice question. A text box for the person's own words always
/// goes under the options.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub id: String,
    pub prompt: String,
    pub options: Vec<QuestionOption>,
    pub allow_multiple: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuestionAnswer {
    pub question_id: String,
    /// Ids of the ticked options.
    pub selected: Vec<String>,
    /// What the person typed; empty when nothing.
    pub text: String,
}

/// A turn waiting on the person.
#[derive(Clone, Debug, PartialEq)]
pub enum Prompt {
    /// A tool that is set to ask first. Allow once, or refuse.
    Approval {
        turn_id: String,
        tool_use_id: String,
        /// The row label ("Run", "Delete").
        tool: String,
        summary: String,
        /// Everything the tool was given, as indented JSON.
        input: String,
    },
    Questions {
        turn_id: String,
        tool_use_id: String,
        title: String,
        questions: Vec<Question>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum PromptEvent {
    /// Show this and answer it with its `tool_use_id`.
    Open { chat_id: String, prompt: Prompt },
    /// It was answered or the turn ended: take it off the screen.
    Closed { chat_id: String, tool_use_id: String },
}

/// The most of a running command's output a card holds, and what is left after
/// a cut (today's `useShellStream.ts`). Only the live view is cut: the call's
/// result and the saved chat keep the whole.
pub const LIVE_OUTPUT_MAX: usize = 256 * 1024;
pub const LIVE_OUTPUT_KEEP: usize = 192 * 1024;

/// Add `more` to live output, dropping the oldest once it is too long.
pub fn push_tail(text: &mut String, more: &str) {
    if text.len() + more.len() <= LIVE_OUTPUT_MAX {
        text.push_str(more);
        return;
    }
    let after = |s: &str, mut at: usize| {
        while !s.is_char_boundary(at) {
            at += 1;
        }
        at
    };
    if more.len() >= LIVE_OUTPUT_KEEP {
        text.clear();
        text.push_str(&more[after(more, more.len() - LIVE_OUTPUT_KEEP)..]);
    } else {
        let from = after(text, text.len().saturating_sub(LIVE_OUTPUT_KEEP - more.len()));
        text.drain(..from);
        text.push_str(more);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChatEvent {
    TurnStarted { chat_id: String, turn_id: String, started_at: i64 },
    /// Add the item, or replace the one with the same id.
    ItemUpsert { chat_id: String, item: Item },
    /// Append to the Assistant or Thinking item with this id.
    TextDelta { chat_id: String, item_id: String, text: String },
    /// Append to the Tool item's `args` while they arrive.
    ArgsDelta { chat_id: String, item_id: String, text: String },
    /// Append to the Tool item's `output` while the command runs.
    OutputDelta { chat_id: String, item_id: String, text: String },
    TurnFinished { chat_id: String, turn_id: String },
    TurnFailed { chat_id: String, turn_id: String, error: String },
}
