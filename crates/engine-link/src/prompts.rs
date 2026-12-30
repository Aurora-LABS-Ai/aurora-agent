//! Approvals and question cards: what is waiting on the person, and the only
//! ways it is answered. Nothing here ever says yes by itself: until the
//! window takes [`PromptEvent`]s, and whenever something is closed unanswered,
//! the answer is no.

use std::collections::HashMap;

use aurora_chat_model::{Prompt, PromptEvent, Question, QuestionAnswer, QuestionOption};
use serde_json::{json, Value};

use crate::tool_text;

/// Said to the model when nothing can draw its question. The same next step
/// the engine gives a client with no window.
const NO_CARDS: &str = "Question cards cannot be shown in this window yet. Ask the question in \
                        plain text in your reply and end your turn; the user answers in their \
                        next message.";
const NO_QUESTIONS: &str =
    "ask_question: provide a non-empty `questions` array, each with `prompt` and `options`.";

/// What the engine must be told.
#[derive(Debug, PartialEq)]
pub enum Reply {
    Approval { turn_id: String, tool_name: String, allow: bool },
    Tool { turn_id: String, tool_use_id: String, content: String, is_error: bool },
}

enum Waiting {
    Approval { tool_name: String },
    Questions(Vec<Question>),
}

struct Pending {
    turn_id: String,
    chat_id: String,
    waiting: Waiting,
}

impl Pending {
    fn refusal(&self, tool_use_id: &str) -> Reply {
        match &self.waiting {
            Waiting::Approval { tool_name } => Reply::Approval {
                turn_id: self.turn_id.clone(),
                tool_name: tool_name.clone(),
                allow: false,
            },
            Waiting::Questions(_) => Reply::Tool {
                turn_id: self.turn_id.clone(),
                tool_use_id: tool_use_id.to_string(),
                content: NO_CARDS.to_string(),
                is_error: true,
            },
        }
    }
}

#[derive(Default)]
pub struct Prompts {
    /// The window's end. `None` until it says it can show prompts.
    drawer: Option<async_channel::Sender<PromptEvent>>,
    /// By tool call id.
    pending: HashMap<String, Pending>,
}

impl Prompts {
    pub fn draw_on(&mut self, drawer: async_channel::Sender<PromptEvent>) {
        self.drawer = Some(drawer);
    }

    fn show(&self, chat_id: &str, prompt: Prompt) -> bool {
        self.drawer.as_ref().is_some_and(|drawer| {
            drawer.try_send(PromptEvent::Open { chat_id: chat_id.to_string(), prompt }).is_ok()
        })
    }

    fn closed(&self, chat_id: &str, tool_use_id: &str) {
        if let Some(drawer) = &self.drawer {
            let _ = drawer.try_send(PromptEvent::Closed {
                chat_id: chat_id.to_string(),
                tool_use_id: tool_use_id.to_string(),
            });
        }
    }

    /// A tool set to ask first. `chat_id` is `None` for a turn that is not
    /// this window's. Returns the refusal when nothing can ask the person.
    pub fn approval(&mut self, chat_id: Option<String>, payload: &Value) -> Option<Reply> {
        let text = |key: &str| payload[key].as_str().unwrap_or_default().to_string();
        let (turn_id, tool_use_id, tool_name) = (text("turnId"), text("toolUseId"), text("toolName"));
        // The engine keys a waiting request by turn and tool name, so an older
        // one of the same pair can no longer be answered: take it off screen.
        let replaced: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, p)| {
                p.turn_id == turn_id
                    && matches!(&p.waiting, Waiting::Approval { tool_name: t } if *t == tool_name)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in replaced {
            if let Some(old) = self.pending.remove(&id) {
                self.closed(&old.chat_id, &id);
            }
        }
        let refuse = Reply::Approval { turn_id: turn_id.clone(), tool_name: tool_name.clone(), allow: false };
        let Some(chat_id) = chat_id else { return Some(refuse) };
        let (tool, summary) = tool_text::label(&tool_name, &payload["input"]);
        let input = serde_json::to_string_pretty(&payload["input"]).unwrap_or_default();
        let prompt = Prompt::Approval {
            turn_id: turn_id.clone(),
            tool_use_id: tool_use_id.clone(),
            tool,
            summary,
            input,
        };
        if !self.show(&chat_id, prompt) {
            return Some(refuse);
        }
        let waiting = Waiting::Approval { tool_name };
        self.pending.insert(tool_use_id, Pending { turn_id, chat_id, waiting });
        None
    }

    /// The engine's `ask_question` waiting for an answer.
    pub fn question(&mut self, chat_id: Option<String>, payload: &Value) -> Option<Reply> {
        let text = |key: &str| payload[key].as_str().unwrap_or_default().to_string();
        let (turn_id, tool_use_id) = (text("turnId"), text("toolUseId"));
        let reply = |content: &str| {
            Some(Reply::Tool {
                turn_id: turn_id.clone(),
                tool_use_id: tool_use_id.clone(),
                content: content.to_string(),
                is_error: true,
            })
        };
        if payload["name"] != "ask_question" {
            return reply("This tool cannot run in the native window yet. Carry on without it.");
        }
        let questions = parse(&payload["input"]);
        if questions.is_empty() {
            return reply(NO_QUESTIONS);
        }
        let Some(chat_id) = chat_id else { return reply(NO_CARDS) };
        let prompt = Prompt::Questions {
            turn_id: turn_id.clone(),
            tool_use_id: tool_use_id.clone(),
            title: first_text(&payload["input"], &["title"]).unwrap_or_else(|| "Questions".into()),
            questions: questions.clone(),
        };
        if !self.show(&chat_id, prompt) {
            return reply(NO_CARDS);
        }
        let waiting = Waiting::Questions(questions);
        self.pending.insert(tool_use_id, Pending { turn_id, chat_id, waiting });
        None
    }

    pub fn answer_approval(&mut self, tool_use_id: &str, allow: bool) -> Result<Reply, String> {
        let Some(Pending { waiting: Waiting::Approval { .. }, .. }) = self.pending.get(tool_use_id) else {
            return Err("that approval is no longer waiting".into());
        };
        let pending = self.pending.remove(tool_use_id).ok_or("that approval is no longer waiting")?;
        self.closed(&pending.chat_id, tool_use_id);
        let Waiting::Approval { tool_name } = pending.waiting else {
            return Err("that approval is no longer waiting".into());
        };
        Ok(Reply::Approval { turn_id: pending.turn_id, tool_name, allow })
    }

    /// `None` is Skip.
    pub fn answer_questions(
        &mut self,
        tool_use_id: &str,
        answers: Option<&[QuestionAnswer]>,
    ) -> Result<Reply, String> {
        let Some(Pending { waiting: Waiting::Questions(questions), .. }) = self.pending.get(tool_use_id)
        else {
            return Err("that question is no longer waiting".into());
        };
        let content = envelope(questions, answers);
        let pending = self.pending.remove(tool_use_id).ok_or("that question is no longer waiting")?;
        self.closed(&pending.chat_id, tool_use_id);
        Ok(Reply::Tool {
            turn_id: pending.turn_id,
            tool_use_id: tool_use_id.to_string(),
            content,
            is_error: false,
        })
    }

    /// A question answered outside the window: its card goes away.
    pub fn answered_elsewhere(&mut self, tool_use_id: &str) {
        if let Some(pending) = self.pending.remove(tool_use_id) {
            self.closed(&pending.chat_id, tool_use_id);
        }
    }

    /// Refuse everything still waiting that `which(turn_id, chat_id)` picks.
    pub fn refuse(&mut self, which: impl Fn(&str, &str) -> bool) -> Vec<Reply> {
        let ids: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, p)| which(&p.turn_id, &p.chat_id))
            .map(|(id, _)| id.clone())
            .collect();
        ids.iter()
            .filter_map(|id| {
                let pending = self.pending.remove(id)?;
                self.closed(&pending.chat_id, id);
                Some(pending.refusal(id))
            })
            .collect()
    }
}

fn first_text(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| value[*key].as_str().filter(|t| !t.trim().is_empty()))
        .map(str::to_string)
}

fn first_list<'a>(value: &'a Value, keys: &[&str]) -> &'a [Value] {
    keys.iter().find_map(|key| value[*key].as_array()).map_or(&[], Vec::as_slice)
}

/// The model's arguments as questions, as forgiving as today's window
/// (`question-bridge.ts::normalizeAskQuestionArgs`).
fn parse(input: &Value) -> Vec<Question> {
    first_list(input, &["questions", "items", "prompts"])
        .iter()
        .enumerate()
        .filter_map(|(n, raw)| {
            let prompt = first_text(raw, &["prompt", "question", "text"])?;
            let options = first_list(raw, &["options", "choices", "answers"])
                .iter()
                .enumerate()
                .filter_map(|(i, option)| {
                    let id = format!("opt{}", i + 1);
                    if let Some(label) = option.as_str() {
                        return Some(QuestionOption { id, label: label.to_string() });
                    }
                    let label = first_text(option, &["label", "value", "text"])?;
                    Some(QuestionOption { id: first_text(option, &["id"]).unwrap_or(id), label })
                })
                .collect();
            let allow_multiple = ["allowMultiple", "allow_multiple", "multiple"]
                .iter()
                .any(|key| raw[*key] == true);
            let id = first_text(raw, &["id"]).unwrap_or_else(|| format!("q{}", n + 1));
            Some(Question { id, prompt, options, allow_multiple })
        })
        .collect()
}

/// The tool result, byte for byte as today's window writes it
/// (`aurora-tools.ts::runAskQuestion`).
fn envelope(questions: &[Question], answers: Option<&[QuestionAnswer]>) -> String {
    let responses: Vec<Value> = questions
        .iter()
        .map(|question| {
            let answer = answers
                .and_then(|all| all.iter().find(|a| a.question_id == question.id))
                .and_then(|answer| {
                    let mut parts: Vec<&str> = answer
                        .selected
                        .iter()
                        .map(|id| {
                            question.options.iter().find(|o| o.id == *id).map_or(id.as_str(), |o| &o.label)
                        })
                        .collect();
                    if !answer.text.trim().is_empty() {
                        parts.push(answer.text.trim());
                    }
                    (!parts.is_empty()).then(|| parts.join(", "))
                });
            json!({ "id": question.id, "prompt": question.prompt, "answer": answer })
        })
        .collect();
    json!({ "skipped": answers.is_none(), "responses": responses }).to_string()
}

#[cfg(test)]
mod tests;
