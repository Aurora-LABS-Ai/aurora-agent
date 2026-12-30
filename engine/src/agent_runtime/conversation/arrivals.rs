//! What arrives while a turn's tools run, and how it joins the turn.
//!
//! A person types a follow-up, a background process ends, a sub-agent reports:
//! each is queued on the session (`agent_enqueue_message`) and rides in on the
//! next tool message, so the model reads it at its next step instead of when
//! the turn is over.
//!
//! There are two places a tool message is finished, and both must do this:
//!
//! * the turn loop, between a tool batch and the next request;
//! * [`ConversationRuntime::serve_tool_bridge`], for a provider that keeps one
//!   request open for the whole turn and has its tools answered on it (Cursor).
//!
//! It lived inline in the turn loop only. On Cursor the loop's boundary is the
//! end of the turn, so a follow-up typed during a Cursor turn waited for the
//! turn to end, and so did process endings and sub-agent reports (Alvan's
//! report, 2026-12-06). One function, called from both, is what keeps the two
//! paths from drifting again.

use super::*;

impl ConversationRuntime {
    /// Move everything queued for this conversation onto `tool_msg`, then the
    /// running sub-agents' trailer. Returns one event per queued message, for
    /// the window to clear its pending pill and draw the row; the caller sends
    /// them with its own numbering.
    ///
    /// `read_output_calls`: the batch's `shell_read_output` call ids, so a
    /// background process ending the model has just READ is not announced to it
    /// a second time (see `process_ending_already_read`).
    pub(super) fn attach_arrivals(
        &self,
        tool_msg: &mut ConversationMessage,
        session: &mut Session,
        read_output_calls: &[String],
    ) -> Vec<AssistantEvent> {
        let mut events = Vec::new();

        for id in endings_read_in(&tool_msg.blocks, read_output_calls) {
            session.endings_read.insert(id);
        }
        // Every message queued since the last boundary, oldest first. A
        // person's note and two agents' reports can all be waiting; each gets
        // its own block on this one tool message, in the order they arrived, so
        // the model reads them in the order they happened.
        for queued in session.take_queued_messages() {
            if process_ending_already_read(&queued, &session.endings_read) {
                continue;
            }
            // Three things ride this queue, and they are not the same kind of
            // thing. A person's message goes in as text on the tool message —
            // that is a message, and it belongs in the conversation as one. A
            // background process ending or a sub-agent finishing is not
            // anybody's words, so each goes in as its own block; that is what
            // lets a RELOADED thread still tell them apart, which a
            // display-only flag could not (the flag lives in the event, the
            // transcript is rebuilt from the blocks).
            match queued.origin {
                crate::agent_runtime::types::InjectedOrigin::Process => {
                    tool_msg.blocks.push(ContentBlock::ProcessEvent {
                        // The transcript's one line, in the checklist beat's
                        // shape; the model's copy keeps the ids.
                        summary: queued
                            .display_text
                            .clone()
                            .unwrap_or_else(|| queued.text.clone()),
                        detail: queued.text.clone(),
                        created_at: queued.queued_at_ms,
                    });
                }
                crate::agent_runtime::types::InjectedOrigin::Subagent => {
                    let meta = queued.agent.clone().unwrap_or_else(|| {
                        crate::agent_runtime::types::AgentReportMeta {
                            agent_id: String::new(),
                            name: None,
                            status: "completed".to_string(),
                        }
                    });
                    tool_msg.blocks.push(ContentBlock::AgentReport {
                        agent_id: meta.agent_id,
                        name: meta.name,
                        status: meta.status,
                        summary: queued
                            .display_text
                            .clone()
                            .unwrap_or_else(|| queued.text.clone()),
                        detail: queued.text.clone(),
                        created_at: queued.queued_at_ms,
                    });
                }
                crate::agent_runtime::types::InjectedOrigin::User => {
                    // A composer mid-turn message gets the framing preamble so
                    // the model knows it arrived while the tools above were
                    // running — "don't run pnpm" landing after the lint output
                    // is otherwise a contradiction the model has to guess at.
                    let injected_text = if let Some(kind) = queued.subagent_kind {
                        kind.frame(&queued.text)
                    } else if queued.mid_turn {
                        format!(
                            "{}\n{}",
                            crate::agent_runtime::session::MID_TURN_PREAMBLE,
                            queued.text
                        )
                    } else {
                        queued.text.clone()
                    };
                    tool_msg.blocks.push(ContentBlock::Text {
                        text: injected_text,
                    });
                    // Composer pill metadata rides on the tool message itself,
                    // so a reload can re-render the injected row's chips — the
                    // same persistence channel a normal user message uses.
                    tool_msg.attached_prompt_chips = queued.chips.clone();
                }
                crate::agent_runtime::types::InjectedOrigin::Delegate => {
                    // Sent from outside the window. The text already opens
                    // with its `<message_source>` line (who sent it, and that
                    // it arrived mid-turn), so it goes in as is, without the
                    // preamble that says "the user sent this".
                    tool_msg.blocks.push(ContentBlock::Text {
                        text: queued.text.clone(),
                    });
                }
            }
            // The event carries the DISPLAY text: what the user typed, not the
            // model copy with the resolved directive block. A sub-agent's
            // report also sends the model's copy, which is the report itself
            // and what the card opens.
            let detail = (queued.origin == crate::agent_runtime::types::InjectedOrigin::Subagent)
                .then(|| queued.text.clone());
            let display = queued.display_text.unwrap_or(queued.text);
            events.push(AssistantEvent::QueuedMessageInjected {
                text: display,
                chips: queued.chips,
                origin: queued.origin,
                agent: queued.agent,
                detail,
            });
        }

        // ── Running sub-agents ───────────────────────────────────────────
        //
        // Last on the message, after any report that just arrived: the parent
        // reads its tool output, then what finished, then who is still out and
        // what they are doing. Written once, here, and never rebuilt (see
        // `ContentBlock::AgentActivity`). No event: the user never sees this
        // block.
        if let Some(block) = self.running_agents.as_deref().and_then(|registry| {
            crate::agent_runtime::subagents::trailer::running_agents_block(
                registry,
                &session.thread_id,
            )
        }) {
            tool_msg.blocks.push(ContentBlock::AgentActivity {
                detail: block,
                created_at: chrono::Utc::now().timestamp_millis(),
            });
        }

        events
    }
}

/// The text a model reads for what [`ConversationRuntime::attach_arrivals`]
/// put on a tool message, in order: the same flattening a provider's history
/// builder gives these blocks (`api/cursor/history.rs::text_of`). Tool results
/// are not arrivals and are left out.
pub(super) fn arrival_text(blocks: &[ContentBlock]) -> String {
    let mut parts = Vec::new();
    for block in blocks {
        match block {
            ContentBlock::Text { text } if !text.is_empty() => parts.push(text.as_str()),
            ContentBlock::ProcessEvent { detail, .. }
            | ContentBlock::AgentReport { detail, .. }
            | ContentBlock::AgentActivity { detail, .. }
                if !detail.is_empty() =>
            {
                parts.push(detail.as_str());
            }
            _ => {}
        }
    }
    parts.join("\n")
}

/// A tool result as it goes back on an open stream, with whatever arrived
/// during the batch after it.
///
/// A provider that keeps the request open reads only its tool results until
/// the turn ends, so the last result of the batch is the one place a follow-up
/// can reach the model now. In the saved conversation the arrival is its own
/// block after the results, which is how every later request replays it.
pub(super) fn result_with_arrivals(result: &str, arrivals: &str) -> String {
    if arrivals.is_empty() {
        result.to_string()
    } else {
        format!("{result}\n\n{arrivals}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrivals_are_read_in_order_and_results_are_left_out() {
        let blocks = vec![
            ContentBlock::ToolResult {
                tool_use_id: "t1".into(),
                content: "file contents".into(),
                is_error: None,
            },
            ContentBlock::Text {
                text: "stop, use pnpm".into(),
            },
            ContentBlock::ProcessEvent {
                summary: "Finished build".into(),
                detail: "Process p1 ended with exit 0".into(),
                created_at: 0,
            },
        ];
        assert_eq!(
            arrival_text(&blocks),
            "stop, use pnpm\nProcess p1 ended with exit 0"
        );
    }

    #[test]
    fn a_result_is_untouched_when_nothing_arrived() {
        assert_eq!(result_with_arrivals("ok", ""), "ok");
        assert_eq!(
            result_with_arrivals("ok", "stop, use pnpm"),
            "ok\n\nstop, use pnpm"
        );
    }
}
