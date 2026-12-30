//! [`CursorAdapter`] — Aurora's turn loop driving Cursor's agent service.
//!
//! Everything protocol-shaped lives in [`super::session`]; this is the
//! translation layer between that and [`StreamingApiClient`]:
//!
//! - resolve a fresh access token per turn (forced refresh once on a 401),
//! - map Aurora's messages onto Cursor's history format ([`super::history`]),
//! - map [`TurnEvent`]s back onto [`AssistantEvent`]s,
//! - reconstruct the final assistant message the runtime persists.
//!
//! ## Token accounting
//!
//! Cursor reports a **single** counter per turn (`TokenDeltaUpdate`) with no
//! prompt/completion split. It also sends `ConversationTokenDetails` in its
//! checkpoint updates. That message contains the current conversation's exact
//! `used_tokens`, including Cursor's server-injected context. Aurora derives
//! the input side as `used_tokens - output_tokens`, preserving Cursor's exact
//! total for the context ring.
//!
//! Some Cursor runs omit the checkpoint. Those fall back to Aurora's tokenizer
//! ([`crate::services::token_service`], tiktoken) over exactly what this turn
//! sends — system prompt, history, and tool schemas. That is an estimate, not
//! a measurement: tiktoken's vocabulary is not Grok's or Claude's, and
//! Cursor's server prepends a system prompt of its own that Aurora cannot see
//! or size. Only this fallback is flagged `estimated: true`.

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::agent_runtime::api_client::{ApiError, ApiRequest, StreamingApiClient, TurnUsage};
use crate::agent_runtime::events::AssistantEvent;
use crate::agent_runtime::types::{ContentBlock, ConversationMessage, TokenUsage};
use crate::api::client::ProviderConfigSnapshot;
use crate::api::provider_kernel_adapter::unprefix_model;

use super::history;
use super::session::{self, DoneReason, PumpMessage, RunTurn, ToolExchange, TurnEvent};

pub struct CursorAdapter {
    config: ProviderConfigSnapshot,
}

impl CursorAdapter {
    #[must_use]
    pub fn new(config: ProviderConfigSnapshot) -> Self {
        Self { config }
    }
}

/// Collect one turn's events into the final assistant message.
///
/// Text arrives as many deltas and must be concatenated into a single block;
/// thinking likewise. Tool calls become their own blocks in arrival order.
#[derive(Default)]
struct TurnAccumulator {
    text: String,
    thinking: String,
    tool_uses: Vec<ContentBlock>,
    /// Cursor's own thinking time for this segment, summed across stretches.
    thinking_ms: u64,
    tokens: u32,
    context_used_tokens: Option<u32>,
    /// What the tools answered on the open stream this turn, in tokens. It is
    /// in Cursor's context now, though the request that opened the stream
    /// never carried it, so the local count of the conversation adds it.
    /// Belongs to the turn, like `tokens`.
    result_tokens: u32,
    /// Kinds of the calls Cursor answered itself this turn, in order. Belongs
    /// to the turn, like `tokens`.
    server_calls: Vec<String>,
    /// Cursor's own count of what the turn produced, when the server sends it
    /// at the end. Exact, so it wins over the sum of `TokenDeltaUpdate`s.
    exact_output_tokens: Option<u32>,
}

impl TurnAccumulator {
    /// Close off one message's worth of blocks and keep accumulating.
    ///
    /// A bidirectional turn is several assistant messages on one connection:
    /// the model talks, calls a tool, reads the result, then talks again — and
    /// the transcript has to record that as separate messages so each
    /// `tool_use` sits with the text that produced it.
    ///
    /// The token counter is deliberately **not** reset. Cursor reports one
    /// figure for the whole turn with no per-message split, so it belongs to
    /// the turn; zeroing it here would throw away everything counted before
    /// the first tool call.
    fn take_segment(&mut self) -> Vec<ContentBlock> {
        Self {
            text: std::mem::take(&mut self.text),
            thinking: std::mem::take(&mut self.thinking),
            tool_uses: std::mem::take(&mut self.tool_uses),
            thinking_ms: std::mem::take(&mut self.thinking_ms),
            tokens: 0,
            context_used_tokens: None,
            result_tokens: 0,
            server_calls: Vec::new(),
            exact_output_tokens: None,
        }
        .into_blocks()
    }

    /// How full the conversation is at this point of the turn, for the ring:
    /// Cursor's own checkpoint when it sent a believable one, else the local
    /// count of what was sent, what the tools answered and what was written.
    fn context_reading(&self, sent_tokens: u32) -> AssistantEvent {
        // Quiet: this runs after every tool batch, and the settled reading at
        // the end of the turn logs a dropped checkpoint once.
        let usage = settle_usage(
            sent_tokens.saturating_add(self.result_tokens),
            self.exact_output_tokens.unwrap_or(self.tokens),
            self.context_used_tokens,
            false,
        );
        AssistantEvent::ContextReading {
            used_tokens: usage.input_tokens.saturating_add(usage.output_tokens),
            estimated: usage.estimated == Some(true),
        }
    }

    fn into_blocks(self) -> Vec<ContentBlock> {
        let mut blocks = Vec::new();
        if !self.thinking.is_empty() {
            blocks.push(ContentBlock::Thinking {
                text: self.thinking,
                // Cursor issues no reasoning signature, and a signature from
                // one provider is meaningless to another — so there is
                // nothing to persist and nothing to replay.
                signature: None,
                duration_ms: (self.thinking_ms > 0).then_some(self.thinking_ms),
            });
        }
        if !self.text.is_empty() {
            blocks.push(ContentBlock::Text { text: self.text });
        }
        blocks.extend(self.tool_uses);
        blocks
    }
}

#[async_trait::async_trait]
impl StreamingApiClient for CursorAdapter {
    async fn stream(
        &self,
        request: ApiRequest<'_>,
        event_sink: mpsc::Sender<AssistantEvent>,
        cancel_token: CancellationToken,
    ) -> Result<TurnUsage, ApiError> {
        if cancel_token.is_cancelled() {
            return Err(ApiError::Cancelled);
        }

        let model = unprefix_model(request.model, &self.config.provider_id).to_string();
        let input = history::build_turn_input(request.system_prompt, request.messages);
        let tools = history::build_tools(request.tools);

        let mut access = super::auth::fresh_access(false)
            .await
            .map_err(ApiError::Provider)?;

        // One retry on an auth failure: a token that has not expired can
        // still be dead (password change, session revoked), and that only
        // reveals itself here.
        let mut refreshed_once = false;

        // What this request puts on the wire, counted once: the ring's reading
        // from the first moment of the turn, and the base every later reading
        // adds to. The whole turn is this one request, so without a reading
        // now a new chat shows no ring until the turn is over.
        let sent_tokens = estimate_prompt_tokens(&input, &tools, &model);
        if sent_tokens > 0 {
            let _ = event_sink
                .send(TurnAccumulator::default().context_reading(sent_tokens))
                .await;
        }

        loop {
            let (tx, mut rx) = mpsc::channel::<PumpMessage>(64);

            let turn = RunTurn {
                access_token: &access,
                model: &model,
                input: input.clone(),
                tools: tools.clone(),
                in_stream_tools: request.tool_bridge.is_some(),
            };

            let sink = event_sink.clone();
            let cancel = cancel_token.clone();
            // Owned for the pump task. `None` keeps the old behaviour: report
            // the call and end the turn.
            let bridge = request.tool_bridge.cloned();
            let counting_model = model.clone();
            let pump = tokio::spawn(async move {
                let mut acc = TurnAccumulator::default();
                let mut done = DoneReason::Stop;

                while let Some(message) = rx.recv().await {
                    let event = match message {
                        PumpMessage::Event(event) => event,
                        // The model called a tool and the connection is parked
                        // on the answer.
                        PumpMessage::Tools(exchange) => {
                            let ToolExchange { calls, reply } = exchange;

                            // The UI hears about the call here rather than
                            // from the session, because only this channel
                            // orders it against the text that preceded it.
                            for call in &calls {
                                acc.tool_uses.push(ContentBlock::ToolUse {
                                    id: call.id.clone(),
                                    name: call.name.clone(),
                                    input: call.input.clone(),
                                });
                                let _ = sink
                                    .send(AssistantEvent::ToolUse {
                                        id: call.id.clone(),
                                        name: call.name.clone(),
                                        input: call.input.clone(),
                                    })
                                    .await;
                            }

                            // Close the message that made the call before
                            // running it, so the runtime writes the pair in
                            // the order the transcript requires.
                            let assistant = ConversationMessage::assistant(
                                acc.take_segment(),
                                crate::api::provider_kernel_adapter::now_unix_ms(),
                            );

                            match &bridge {
                                Some(bridge) => {
                                    if let Some(answer) = bridge.run(assistant, calls).await {
                                        // The answers are in the model's
                                        // context from here on: count them and
                                        // move the ring before the model reads
                                        // them.
                                        acc.result_tokens = acc.result_tokens.saturating_add(
                                            count_result_tokens(&answer.results, &counting_model),
                                        );
                                        let _ = sink.send(acc.context_reading(sent_tokens)).await;
                                        let _ = reply.send(answer.results);
                                    }
                                    // Dropping `reply` unanswered is the
                                    // signal the session reads as "the
                                    // runtime is gone, end the turn".
                                }
                                None => drop(reply),
                            }
                            continue;
                        }
                    };
                    match event {
                        TurnEvent::Text(delta) => {
                            acc.text.push_str(&delta);
                            let _ = sink.send(AssistantEvent::TextDelta { delta }).await;
                        }
                        TurnEvent::Thinking(delta) => {
                            acc.thinking.push_str(&delta);
                            let _ = sink
                                .send(AssistantEvent::Thinking {
                                    text: delta,
                                    signature: None,
                                })
                                .await;
                        }
                        TurnEvent::ToolCall { id, name, args } => {
                            acc.tool_uses.push(ContentBlock::ToolUse {
                                id: id.clone(),
                                name: name.clone(),
                                input: args.clone(),
                            });
                            let _ = sink
                                .send(AssistantEvent::ToolUse {
                                    id,
                                    name,
                                    input: args,
                                })
                                .await;
                        }
                        TurnEvent::Usage { tokens } => {
                            // A per-delta counter, so accumulate rather than
                            // overwrite — the last update is not the total.
                            acc.tokens =
                                acc.tokens.saturating_add(tokens.unwrap_or(0).max(0) as u32);
                        }
                        TurnEvent::ContextUsage { used_tokens } => {
                            // A checkpoint is a full snapshot, not a delta. The
                            // latest one is the state Cursor finished with.
                            acc.context_used_tokens = Some(used_tokens);
                            let _ = sink.send(acc.context_reading(sent_tokens)).await;
                        }
                        TurnEvent::ServerToolCall { label } => acc.server_calls.push(label),
                        TurnEvent::ThinkingDuration { ms } => {
                            acc.thinking_ms = acc.thinking_ms.saturating_add(ms);
                        }
                        // Input here is summed over every step Cursor ran, so
                        // it is what the turn cost, never how full the context
                        // is; the session logs it. Output is exact.
                        TurnEvent::TurnTotals(totals) => {
                            acc.exact_output_tokens =
                                Some(u32::try_from(totals.output).unwrap_or(u32::MAX));
                        }
                        TurnEvent::Done(reason) => done = reason,
                    }
                }
                let _ = cancel; // held so the sink outlives the stream
                (acc, done)
            });

            let outcome = session::run_turn(turn, tx, cancel_token.clone()).await;
            let (acc, done) = pump
                .await
                .map_err(|err| ApiError::Provider(format!("Cursor event pump failed: {err}")))?;

            if let Err(err) = outcome {
                if !refreshed_once && looks_like_auth_failure(&err) {
                    refreshed_once = true;
                    access = super::auth::fresh_access(true)
                        .await
                        .map_err(ApiError::Provider)?;
                    continue;
                }
                return Err(ApiError::Provider(err));
            }

            return match done {
                DoneReason::Error(err) => {
                    if !refreshed_once && looks_like_auth_failure(&err) {
                        refreshed_once = true;
                        access = super::auth::fresh_access(true)
                            .await
                            .map_err(ApiError::Provider)?;
                        continue;
                    }
                    if err == "cancelled" {
                        Err(ApiError::Cancelled)
                    } else {
                        Err(ApiError::Provider(err))
                    }
                }
                reason => {
                    let stop_reason = match reason {
                        DoneReason::ToolCalls => "tool_use",
                        _ => "end_turn",
                    }
                    .to_string();

                    // The local count is what the request sent PLUS what the
                    // tools answered on the open stream: both are in the
                    // conversation Cursor now holds. Left out, a turn that read
                    // large files settled low, and a true checkpoint looked
                    // implausibly high beside it.
                    let usage = resolve_usage(
                        sent_tokens.saturating_add(acc.result_tokens),
                        acc.exact_output_tokens.unwrap_or(acc.tokens),
                        acc.context_used_tokens,
                    );
                    let notices = server_call_notice(&acc.server_calls).into_iter().collect();
                    // Cursor's adapter used to return usage only in
                    // `TurnUsage`. The frontend listens to streamed Usage
                    // events, so it never saw that value and ran its local
                    // transcript estimator instead. Emit the settled reading
                    // through the same contract as every other provider.
                    let _ = event_sink.send(AssistantEvent::Usage(usage.clone())).await;
                    let blocks = acc.into_blocks();
                    let assistant_message = ConversationMessage::assistant_with_usage(
                        blocks,
                        usage.clone(),
                        crate::api::provider_kernel_adapter::now_unix_ms(),
                    );

                    Ok(TurnUsage {
                        usage,
                        stop_reason,
                        assistant_message,
                        notices,
                    })
                }
            };
        }
    }
}

/// How far above the local count a Cursor checkpoint may read and still be
/// taken as the conversation's size.
const CHECKPOINT_SANITY_FACTOR: u32 = 3;

/// The note saved under a reply when Cursor answered tool calls itself.
///
/// Without it the only account of those calls is the model's, and in the turn
/// that prompted this the model reported "every file, search, and shell call
/// came back unavailable" while Aurora's log showed no call at all.
fn server_call_notice(labels: &[String]) -> Option<String> {
    if labels.is_empty() {
        return None;
    }
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for label in labels {
        match counts.iter_mut().find(|(seen, _)| *seen == label.as_str()) {
            Some((_, count)) => *count += 1,
            None => counts.push((label.as_str(), 1)),
        }
    }
    let kinds = counts
        .iter()
        .map(|(label, count)| {
            if *count > 1 {
                format!("{label} ×{count}")
            } else {
                (*label).to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let calls = if labels.len() == 1 { "call" } else { "calls" };
    Some(format!(
        "Cursor handled {} tool {calls} itself instead of passing them to Aurora ({kinds}). \
         Aurora never ran them, so what the reply says about their results did not come from \
         Aurora's tools.",
        labels.len()
    ))
}

/// Prefer Cursor's checkpoint total, retaining the local count only as a
/// fallback for runs where the server omits or contradicts the checkpoint.
///
/// A checkpoint far above what this turn sends is not an occupancy reading.
/// One turn reported 1,712,135 tokens for a conversation Aurora sized at a
/// fraction of that, and the meter drew "1.7M of 500K". Cursor's own
/// server-side context (its system prompt, tool listing) is small next to the
/// history, so a reading more than [`CHECKPOINT_SANITY_FACTOR`] times the
/// local count is dropped in favour of the local count.
fn resolve_usage(
    estimated_input_tokens: u32,
    output_tokens: u32,
    context_used_tokens: Option<u32>,
) -> TokenUsage {
    settle_usage(estimated_input_tokens, output_tokens, context_used_tokens, true)
}

/// [`resolve_usage`], saying in the log when a checkpoint is dropped only if
/// `log_dropped`: the live readings during a turn ask the same question after
/// every tool batch.
fn settle_usage(
    estimated_input_tokens: u32,
    output_tokens: u32,
    context_used_tokens: Option<u32>,
    log_dropped: bool,
) -> TokenUsage {
    let ceiling = estimated_input_tokens
        .saturating_add(output_tokens)
        .saturating_mul(CHECKPOINT_SANITY_FACTOR);
    let provider_total = context_used_tokens.filter(|used| {
        let plausible = estimated_input_tokens == 0 || *used <= ceiling;
        if !plausible && log_dropped {
            crate::logging::log_warn(
                "cursor.usage",
                &format!(
                    "ignored Cursor's context reading of {used} tokens; this turn sends about \
                     {estimated_input_tokens}, so the local count is used instead"
                ),
            );
        }
        *used >= output_tokens && *used > 0 && plausible
    });
    let (input_tokens, estimated) = match provider_total {
        Some(total) => (total - output_tokens, None),
        None => (estimated_input_tokens, Some(true)),
    };

    TokenUsage {
        input_tokens,
        output_tokens,
        cache_creation_input_tokens: None,
        cache_read_input_tokens: None,
        estimated,
        // Usage bills against the Cursor subscription, not per token. A dollar
        // figure here would be fiction even when the token total is measured.
        cost_usd: None,
    }
}

/// Count what this turn actually puts on the wire.
///
/// Sizes the same three things the request carries — the system prompt, the
/// history entries, and the tool schemas — rather than re-deriving them from
/// Aurora's stored transcript. Anything conditionally sent must be priced by
/// the view that is *sent*, or the ring drifts from reality in whichever
/// direction the difference falls.
///
/// Cursor's own server-side system prompt is not included, because Aurora
/// cannot see it. The ring will therefore read slightly low, which is the
/// safer direction to be wrong in.
fn estimate_prompt_tokens(
    input: &history::TurnInput,
    tools: &[cursor_proto::agent::McpToolDefinition],
    model: &str,
) -> u32 {
    use crate::services::token_service::TokenService;

    let mut text = String::new();
    for entry in &input.root_messages {
        if let Ok(rendered) = serde_json::to_string(entry) {
            text.push_str(&rendered);
            text.push('\n');
        }
    }
    text.push_str(&input.user_text);

    // Tool schemas are part of every request and are far from free — a large
    // roster is routinely a bigger share of the prompt than the conversation.
    for tool in tools {
        text.push_str(&tool.name);
        text.push_str(&tool.description);
        if let Some(schema) = &tool.input_schema_json {
            text.push_str(schema);
        }
    }

    TokenService::count_tokens_for_model(&text, model)
        .map(|count| count.tokens as u32)
        // A tokenizer that failed to load is not worth failing a turn over;
        // the ring falls back to "unknown" rather than a wrong number.
        .unwrap_or(0)
}

/// Tokens in what one tool batch answered on the open stream. 0 when the
/// tokenizer is unavailable, which leaves the reading low, never wrong high.
fn count_result_tokens(
    results: &[crate::agent_runtime::tool_bridge::BridgeToolResult],
    model: &str,
) -> u32 {
    use crate::services::token_service::TokenService;

    let mut text = String::new();
    for result in results {
        text.push_str(&result.content);
        text.push('\n');
    }
    TokenService::count_tokens_for_model(&text, model)
        .map(|count| count.tokens as u32)
        .unwrap_or(0)
}

/// Whether an upstream failure is worth spending one forced token refresh on.
///
/// Kept narrow on purpose: retrying a non-auth failure with a new token just
/// doubles the wait before showing the same error.
fn looks_like_auth_failure(message: &str) -> bool {
    let lower = message.to_lowercase();
    lower.contains("http 401")
        || lower.contains("http 403")
        || lower.contains("unauthenticated")
        || lower.contains("permission_denied")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reading(acc: &TurnAccumulator, sent_tokens: u32) -> (u32, bool) {
        match acc.context_reading(sent_tokens) {
            AssistantEvent::ContextReading {
                used_tokens,
                estimated,
            } => (used_tokens, estimated),
            other => panic!("expected a context reading, got {other:?}"),
        }
    }

    /// The ring's reading while the one long request runs: what was sent, what
    /// the tools answered on the open stream, and what the model wrote.
    #[test]
    fn a_live_reading_adds_up_the_request_the_tool_answers_and_the_reply() {
        let start = TurnAccumulator::default();
        assert_eq!(reading(&start, 10_000), (10_000, true));

        let later = TurnAccumulator {
            tokens: 300,
            result_tokens: 2_000,
            ..Default::default()
        };
        assert_eq!(reading(&later, 10_000), (12_300, true));
    }

    /// Cursor's own checkpoint is the reading when it is believable, and then
    /// it is not marked as Aurora's estimate.
    #[test]
    fn a_believable_checkpoint_is_the_live_reading() {
        let acc = TurnAccumulator {
            tokens: 300,
            context_used_tokens: Some(15_000),
            ..Default::default()
        };
        assert_eq!(reading(&acc, 10_000), (15_000, false));

        // One far above what the turn holds is dropped, as at the turn's end.
        let wild = TurnAccumulator {
            tokens: 300,
            context_used_tokens: Some(1_712_135),
            ..Default::default()
        };
        assert_eq!(reading(&wild, 10_000), (10_300, true));
    }

    #[test]
    fn deltas_are_concatenated_into_single_blocks() {
        let mut acc = TurnAccumulator::default();
        acc.thinking.push_str("let me ");
        acc.thinking.push_str("think");
        acc.text.push_str("Hello, ");
        acc.text.push_str("world");

        let blocks = acc.into_blocks();
        assert_eq!(blocks.len(), 2);
        assert!(matches!(
            &blocks[0],
            ContentBlock::Thinking { text, .. } if text == "let me think"
        ));
        assert!(matches!(
            &blocks[1],
            ContentBlock::Text { text } if text == "Hello, world"
        ));
    }

    /// Thinking leads, then text, then tool calls — the order the transcript
    /// renders and the runtime replays.
    #[test]
    fn tool_calls_follow_the_prose_in_arrival_order() {
        let mut acc = TurnAccumulator::default();
        acc.text.push_str("Reading it.");
        for id in ["c1", "c2"] {
            acc.tool_uses.push(ContentBlock::ToolUse {
                id: id.into(),
                name: "file_read".into(),
                input: json!({}),
            });
        }

        let blocks = acc.into_blocks();
        assert!(matches!(blocks[0], ContentBlock::Text { .. }));
        assert!(
            matches!(&blocks[1], ContentBlock::ToolUse { id, .. } if id == "c1"),
            "arrival order must survive"
        );
        assert!(matches!(&blocks[2], ContentBlock::ToolUse { id, .. } if id == "c2"));
    }

    #[test]
    fn an_empty_turn_produces_no_blocks() {
        assert!(TurnAccumulator::default().into_blocks().is_empty());
    }

    #[test]
    fn thinking_carries_no_signature() {
        let mut acc = TurnAccumulator::default();
        acc.thinking.push_str("hmm");
        // A signature is issued by one provider and meaningless to another;
        // inventing one here would 400 a later turn on a different provider.
        assert!(matches!(
            &acc.into_blocks()[0],
            ContentBlock::Thinking {
                signature: None,
                ..
            }
        ));
    }

    #[test]
    fn only_auth_failures_earn_a_forced_refresh() {
        assert!(looks_like_auth_failure(
            "Cursor returned HTTP 401 over HTTP/2: "
        ));
        assert!(looks_like_auth_failure("unauthenticated: token expired"));
        assert!(looks_like_auth_failure("HTTP 403"));

        // Retrying these with a fresh token only doubles the wait.
        assert!(!looks_like_auth_failure("Cursor returned HTTP 500"));
        assert!(!looks_like_auth_failure(
            "internal: parse binary: premature EOF"
        ));
        assert!(!looks_like_auth_failure(
            "Cursor stream failed: connection reset"
        ));
    }

    #[test]
    fn cursor_checkpoint_total_is_the_exact_context_reading() {
        let usage = resolve_usage(4_200, 120, Some(9_876));

        assert_eq!(usage.input_tokens, 9_756);
        assert_eq!(usage.output_tokens, 120);
        assert_eq!(usage.total(), 9_876);
        assert_eq!(usage.estimated, None);
    }

    #[test]
    fn missing_or_stale_checkpoint_keeps_the_local_estimate_explicit() {
        for checkpoint in [None, Some(0), Some(119)] {
            let usage = resolve_usage(4_200, 120, checkpoint);

            assert_eq!(usage.input_tokens, 4_200);
            assert_eq!(usage.output_tokens, 120);
            assert_eq!(usage.estimated, Some(true));
        }
    }

    /// The reading behind "1.7M of 500.0K": far above anything the turn sent.
    #[test]
    fn a_checkpoint_far_above_what_the_turn_sends_is_not_the_context_size() {
        let usage = resolve_usage(280_000, 318, Some(1_712_135));

        assert_eq!(usage.input_tokens, 280_000);
        assert_eq!(usage.estimated, Some(true));
    }

    #[test]
    fn calls_cursor_answered_itself_become_one_note_under_the_reply() {
        assert_eq!(server_call_notice(&[]), None);

        let labels = ["Read", "Grep", "Read", "Shell"].map(String::from);
        let note = server_call_notice(&labels).expect("calls happened, so a note is owed");
        assert!(note.contains("4 tool calls"), "{note}");
        assert!(note.contains("Read ×2, Grep, Shell"), "{note}");
        assert!(note.contains("Aurora never ran them"), "{note}");

        let one = server_call_notice(&["Read".to_string()]).unwrap();
        assert!(one.contains("1 tool call itself"), "{one}");
    }

    #[test]
    fn cursors_thinking_time_is_kept_on_the_thinking_block() {
        let mut acc = TurnAccumulator::default();
        acc.thinking.push_str("hmm");
        acc.thinking_ms = 3_400;
        let blocks = acc.take_segment();

        assert!(matches!(
            blocks.as_slice(),
            [ContentBlock::Thinking {
                duration_ms: Some(3_400),
                ..
            }]
        ));
        assert_eq!(acc.thinking_ms, 0, "the next segment starts its own clock");
    }

    fn tool(name: &str, schema: &str) -> cursor_proto::agent::McpToolDefinition {
        cursor_proto::agent::McpToolDefinition {
            name: name.into(),
            tool_name: name.into(),
            provider_identifier: "aurora".into(),
            description: "A tool.".into(),
            input_schema: Vec::new(),
            input_schema_json: Some(schema.into()),
        }
    }

    #[test]
    fn the_context_ring_gets_a_real_number_not_zero() {
        let input = history::build_turn_input(
            Some("You are Aurora's coding agent."),
            &[crate::agent_runtime::types::ConversationMessage {
                event_id: None,
                role: crate::agent_runtime::types::MessageRole::User,
                blocks: vec![ContentBlock::Text {
                    text: "Refactor the parser module.".into(),
                }],
                usage: None,
                timestamp: 0,
                attached_selected_elements: None,
                attached_prompt_chips: None,
                aurora_context: None,
                model: None,
            }],
        );

        let counted = estimate_prompt_tokens(&input, &[], "cursor-grok-4.6-high");
        assert!(
            counted > 0,
            "an empty ring through a filling window is the failure this prevents"
        );
    }

    /// A large tool roster is routinely a bigger share of the prompt than the
    /// conversation, so leaving it out would under-read the ring badly.
    #[test]
    fn tool_schemas_are_counted_as_part_of_the_prompt() {
        let input = history::TurnInput {
            root_messages: vec![],
            user_text: "hi".into(),
        };
        let bare = estimate_prompt_tokens(&input, &[], "cursor-grok-4.6-high");

        let tools: Vec<_> = (0..10)
            .map(|i| {
                tool(
                    &format!("tool_{i}"),
                    r#"{"type":"object","properties":{"path":{"type":"string"},"start":{"type":"integer"}}}"#,
                )
            })
            .collect();
        let with_tools = estimate_prompt_tokens(&input, &tools, "cursor-grok-4.6-high");

        assert!(
            with_tools > bare * 2,
            "tools must move the number materially: {bare} → {with_tools}"
        );
    }

    #[test]
    fn a_longer_conversation_counts_higher() {
        let short = history::TurnInput {
            root_messages: vec![],
            user_text: "hi".into(),
        };
        let long = history::TurnInput {
            root_messages: vec![json!({
                "role": "user",
                "content": [{ "type": "text", "text": "word ".repeat(500) }]
            })],
            user_text: "hi".into(),
        };

        assert!(
            estimate_prompt_tokens(&long, &[], "cursor-grok-4.6-high")
                > estimate_prompt_tokens(&short, &[], "cursor-grok-4.6-high") + 100
        );
    }
}
