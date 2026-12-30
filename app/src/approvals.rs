//! Tools that ask first, and the agent's questions: the engine says what waits
//! (`link.prompts()`), `aurora_transcript::PromptDock` draws it above the
//! message box, and the answer goes back here. There is no "Always": that would
//! change the saved tool settings, which this window does not do yet.

use aurora_chat_model::PromptEvent;
use aurora_engine_link::EngineLink;
use aurora_transcript::PromptAnswer;
use gpui_kit::Context;

use crate::shell::Shell;

impl Shell {
    /// Tell the engine this window shows approvals and questions, and draw them.
    /// Until this is called, a tool that asks is refused.
    pub fn follow_prompts(&mut self, link: &EngineLink, cx: &mut Context<Self>) {
        let events = link.prompts();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this
                    .update(cx, |this, cx| {
                        this.prompts.update(cx, |dock, cx| dock.apply(&event, cx));
                        this.side_chats.prompt(&event, cx);
                        if matches!(event, PromptEvent::Open { .. }) {
                            this.announce_later(false, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn answer_prompt(&mut self, answer: PromptAnswer, cx: &mut Context<Self>) {
        crate::crash_trace::note("answer a prompt");
        let Some(link) = self.engine.link() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let (id, done) = match answer {
                PromptAnswer::Approve { tool_use_id } => {
                    let done = link.answer_approval(&tool_use_id, true).await;
                    (tool_use_id, done)
                }
                // Never offered; were it sent, it would mean "allow this one".
                PromptAnswer::AlwaysApprove { tool_use_id, .. } => {
                    let done = link.answer_approval(&tool_use_id, true).await;
                    (tool_use_id, done)
                }
                PromptAnswer::Reject { tool_use_id } => {
                    let done = link.answer_approval(&tool_use_id, false).await;
                    (tool_use_id, done)
                }
                PromptAnswer::Questions { tool_use_id, answers } => {
                    let done = link.answer_questions(&tool_use_id, answers).await;
                    (tool_use_id, done)
                }
            };
            if let Err(error) = done {
                let _ = this.update(cx, |this, cx| {
                    let reason = format!("{error:#}");
                    this.prompts
                        .update(cx, |dock, cx| dock.failed(&id, reason, cx));
                });
            }
        })
        .detach();
    }
}
