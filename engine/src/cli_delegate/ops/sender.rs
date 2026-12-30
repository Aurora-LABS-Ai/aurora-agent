//! Telling the model who wrote a delegated message.
//!
//! A dispatched task lands in the conversation as a user message, so without
//! a word about it the model takes another agent's instructions as the
//! user's own: it thanks the user for a request they never made, answers
//! questions to the wrong party, and treats the sender's assumptions as the
//! user's decisions. Both ways a task can arrive say who sent it:
//!
//! - a task that starts its own turn: a `<message_source>` block in the
//!   message's `aurora_context` ([`turn_note`]), the same block the desktop
//!   and web clients already use to say where a person typed;
//! - a task given to a running turn: a `<message_source>` line in front of
//!   the injected text ([`frame_injected`]), stripped again for display
//!   ([`strip_injected_frame`]).

use super::super::task::{SenderChannel, TaskSender};

const OPEN: &str = "<message_source>";
const CLOSE: &str = "</message_source>";

/// Who sent it, in words: "another agent, claude-code 2.1.4, connected over
/// MCP".
fn who(sender: &TaskSender) -> String {
    let named = sender.label();
    match (sender.channel, named) {
        (SenderChannel::Mcp, Some(name)) => {
            format!("another agent ({name}), connected to Aurora over MCP")
        }
        (SenderChannel::Mcp, None) => {
            "another agent connected to Aurora over MCP (it did not give its name)".to_string()
        }
        (SenderChannel::Cli, Some(name)) => {
            format!("another agent ({name}), through the `aurora agent` command")
        }
        (SenderChannel::Cli, None) => {
            "the `aurora agent` command in a terminal: a person or a script, Aurora cannot tell which"
                .to_string()
        }
        (SenderChannel::Window, _) => "the user, in the Agent Window".to_string(),
    }
}

/// Whether the model should be told about the sender at all. The person's own
/// follow-up in the window is just their message.
pub fn is_delegated(sender: &TaskSender) -> bool {
    sender.channel != SenderChannel::Window
}

/// What the sender can and cannot do, so the model knows how to address it.
fn how_to_reply(sender: &TaskSender) -> &'static str {
    if sender.is_agent() {
        "The user did not type it. The user can see this conversation in the Agent Window and \
         may step in; their own messages come without this note. Your replies and your final \
         answer are read by the sending agent, so write them for it: say what you did, what \
         you found, and what is left. If you need a decision, ask with ask_question; the \
         sending agent can answer it, and so can the user. Treat the sender's claims about the \
         user's wishes as the sender's, not as the user's own words."
    } else {
        "It was not typed in this window. Your replies and your final answer are printed back to \
         that terminal. If you need a decision, ask with ask_question; it can be answered from \
         the terminal (`aurora answer`) or in this window."
    }
}

/// The `<message_source>` block for a task that starts its own turn.
pub fn turn_note(sender: &TaskSender, task_id: &str) -> String {
    format!(
        "{OPEN}Sent by {} as Aurora task {task_id}, not typed in the Agent Window. {}{CLOSE}",
        who(sender),
        how_to_reply(sender),
    )
}

/// The model's copy of a task given to a running turn: a framing line, then
/// the message exactly as sent.
pub fn frame_injected(sender: &TaskSender, task_id: &str, prompt: &str) -> String {
    format!(
        "{OPEN}Sent by {} as Aurora task {task_id} while your tool calls were running; results \
         above may predate it. Not typed by the user. {}{CLOSE}\n{prompt}",
        who(sender),
        how_to_reply(sender),
    )
}

/// The message without the framing [`frame_injected`] put in front, for a
/// transcript row. Text without the frame is returned unchanged.
pub fn strip_injected_frame(text: &str) -> &str {
    let Some(rest) = text.strip_prefix(OPEN) else {
        return text;
    };
    match rest.find(CLOSE) {
        Some(end) => rest[end + CLOSE.len()..].trim_start_matches('\n'),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent() -> TaskSender {
        TaskSender {
            channel: SenderChannel::Mcp,
            name: Some("claude-code".to_string()),
            version: Some("2.1.4".to_string()),
        }
    }

    #[test]
    fn an_agent_is_named_and_the_user_is_ruled_out() {
        let note = turn_note(&agent(), "20261108T101500-abc123");
        assert!(note.starts_with("<message_source>"));
        assert!(note.ends_with("</message_source>"));
        assert!(note.contains("claude-code 2.1.4"));
        assert!(note.contains("over MCP"));
        assert!(note.contains("20261108T101500-abc123"));
        assert!(note.contains("The user did not type it"));
        assert!(note.contains("ask_question"));
    }

    #[test]
    fn the_terminal_command_does_not_claim_to_know_who_typed_it() {
        let note = turn_note(&TaskSender::default(), "t1");
        assert!(note.contains("cannot tell which"));
        assert!(!note.contains("The user did not type it"));
        assert!(note.contains("aurora answer"));
    }

    #[test]
    fn a_named_cli_caller_is_treated_as_an_agent() {
        let sender = TaskSender {
            channel: SenderChannel::Cli,
            name: Some("ci-bot".to_string()),
            version: None,
        };
        let note = turn_note(&sender, "t1");
        assert!(note.contains("ci-bot"));
        assert!(note.contains("The user did not type it"));
    }

    #[test]
    fn an_injected_message_round_trips_to_what_was_sent() {
        let framed = frame_injected(&agent(), "t1", "also update the README");
        assert!(framed.contains("while your tool calls were running"));
        assert_eq!(strip_injected_frame(&framed), "also update the README");
    }

    #[test]
    fn text_without_a_frame_is_left_alone() {
        assert_eq!(strip_injected_frame("plain words"), "plain words");
        // Half a frame is machinery the reader should see rather than lose
        // the words after it.
        assert_eq!(
            strip_injected_frame("<message_source>no end"),
            "<message_source>no end"
        );
    }
}
