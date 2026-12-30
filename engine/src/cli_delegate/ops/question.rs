//! Aurora's open question, and answering it from outside the window.
//!
//! `ask_question` pauses the turn until somebody answers the card in the Agent
//! Window. A task sent by another agent asks that agent as much as the user,
//! so the sender has to be able to see the question whole and answer it.
//!
//! - **Seeing it**: the transcript already carries the call with its full
//!   input (`tool` line, name `ask_question`) and, once answered, its result.
//!   A call with no result yet, in a run that has not ended, is the open
//!   question ([`pending`]).
//! - **Answering it**: [`answer`] checks the answer against the question,
//!   builds the exact result the card would have sent, and leaves it as
//!   `<id>.answer.json`. The running app's watcher hands it to the waiting
//!   tool call (`watcher::deliver_answer`) and the card closes with the same
//!   choices, so the user sees what was answered.
//!
//! The normalisation here is a port of `normalizeAskQuestionArgs` and
//! `describeAnswer` (`question-bridge.ts`, `aurora-tools.ts`): the model must
//! get the same envelope whether a person clicked or an agent answered.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::super::inbox::Inbox;
use super::super::task::TaskEvent;
use super::transcript;

/// Name of the tool that asks.
pub const ASK_TOOL: &str = "ask_question";
/// Suffix of a waiting answer, beside the task's other files.
pub const ANSWER_SUFFIX: &str = ".answer.json";
/// Format of the answer file.
const ANSWER_FORMAT_VERSION: u32 = 1;

/// One option of a question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuestionOption {
    pub id: String,
    pub label: String,
}

/// One question, normalised the way the card reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionItem {
    pub id: String,
    pub prompt: String,
    pub options: Vec<QuestionOption>,
    pub allow_multiple: bool,
}

/// The question a task is waiting on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingQuestion {
    /// The `ask_question` call. The answer is addressed to it.
    pub tool_use_id: String,
    pub title: Option<String>,
    pub questions: Vec<QuestionItem>,
}

/// What a caller says for one question.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnswerChoice {
    /// The question's id. May be left out when there is one question.
    pub question: Option<String>,
    /// Option ids or labels, matched without case.
    pub choices: Vec<String>,
    /// Free text, the card's "Other".
    pub text: Option<String>,
}

/// What [`answer`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    pub question: PendingQuestion,
    /// One line per question: "confirmation_policy: Ask every time".
    pub summary: Vec<String>,
    /// Whether the running turn took it within the confirmation wait.
    pub confirmed: bool,
}

/// The file the watcher reads.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerFile {
    pub version: u32,
    pub tool_use_id: String,
    /// The tool result the model reads, as the card would have built it.
    pub content: String,
    /// The card's own result shape, so the window can close it with the same
    /// choices (`AskQuestionResult`).
    pub ui_result: Value,
    /// The ids of the questions answered, so the window can tell the card it
    /// is showing is this one.
    #[serde(default)]
    pub question_ids: Vec<String>,
    pub answered_at: String,
}

fn text_of(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .map(str::to_string)
}

fn normalise_options(raw: Option<&Value>) -> Vec<QuestionOption> {
    let Some(list) = raw.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (index, entry) in list.iter().enumerate() {
        let fallback = format!("opt{}", index + 1);
        if let Some(label) = entry.as_str() {
            out.push(QuestionOption { id: fallback, label: label.to_string() });
            continue;
        }
        if entry.is_object() {
            let label = text_of(entry.get("label"))
                .or_else(|| text_of(entry.get("value")))
                .or_else(|| text_of(entry.get("text")));
            let Some(label) = label else { continue };
            out.push(QuestionOption {
                id: text_of(entry.get("id")).unwrap_or(fallback),
                label,
            });
        }
    }
    out
}

/// `normalizeAskQuestionArgs`: the questions the card shows for this input.
pub fn normalise(input: &Value) -> Vec<QuestionItem> {
    let list = input
        .get("questions")
        .or_else(|| input.get("items"))
        .or_else(|| input.get("prompts"))
        .and_then(Value::as_array);
    let Some(list) = list else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (index, raw) in list.iter().enumerate() {
        if !raw.is_object() {
            continue;
        }
        let prompt = text_of(raw.get("prompt"))
            .or_else(|| text_of(raw.get("question")))
            .or_else(|| text_of(raw.get("text")));
        let Some(prompt) = prompt else { continue };
        let options = normalise_options(
            raw.get("options")
                .or_else(|| raw.get("choices"))
                .or_else(|| raw.get("answers")),
        );
        let flag = |key: &str| raw.get(key).and_then(Value::as_bool) == Some(true);
        out.push(QuestionItem {
            id: text_of(raw.get("id")).unwrap_or_else(|| format!("q{}", index + 1)),
            prompt,
            options,
            allow_multiple: flag("allowMultiple") || flag("allow_multiple") || flag("multiple"),
        });
    }
    out
}

/// The question a run is waiting on, if it is waiting on one.
///
/// The LAST `ask_question` call with no result, in a run with no `result`
/// line. An earlier unanswered one cannot still be open: a turn runs one tool
/// batch at a time and the card shows one question at a time.
pub fn pending(events: &[TaskEvent]) -> Option<PendingQuestion> {
    if events.iter().any(|event| matches!(event, TaskEvent::Result { .. })) {
        return None;
    }
    let (index, tool_use_id, input) = events.iter().enumerate().rev().find_map(|(i, event)| {
        match event {
            TaskEvent::Tool { tool_use_id, name, input } if name == ASK_TOOL => {
                Some((i, tool_use_id.clone(), input.clone()))
            }
            _ => None,
        }
    })?;
    let answered = events[index..].iter().any(|event| {
        matches!(event, TaskEvent::ToolResult { tool_use_id: id, .. } if *id == tool_use_id)
    });
    if answered {
        return None;
    }
    let questions = normalise(&input);
    if questions.is_empty() {
        // The card refuses an empty question with an error the model gets,
        // so nothing waits for an answer.
        return None;
    }
    Some(PendingQuestion {
        tool_use_id,
        title: text_of(input.get("title")),
        questions,
    })
}

/// Resolve one choice to an option id, by id first and then by label.
fn option_id(question: &QuestionItem, choice: &str) -> Option<String> {
    let wanted = choice.trim();
    question
        .options
        .iter()
        .find(|option| option.id.eq_ignore_ascii_case(wanted))
        .or_else(|| {
            question
                .options
                .iter()
                .find(|option| option.label.trim().eq_ignore_ascii_case(wanted))
        })
        .map(|option| option.id.clone())
}

/// The card's two results for these choices: the model's envelope and the
/// card's own `AskQuestionResult`. Errors name what the caller got wrong.
pub fn build_result(
    question: &PendingQuestion,
    choices: &[AnswerChoice],
    skipped: bool,
) -> Result<(String, Value, Vec<String>), String> {
    let mut picked: Vec<(String, Vec<String>, Option<String>)> = Vec::new();

    if !skipped {
        if choices.is_empty() {
            return Err("Give at least one answer, or skip the question.".to_string());
        }
        for choice in choices {
            let target = match &choice.question {
                Some(id) => question
                    .questions
                    .iter()
                    .find(|q| q.id.eq_ignore_ascii_case(id.trim()))
                    .ok_or_else(|| {
                        format!(
                            "There is no question {id:?}. The questions are: {}.",
                            question
                                .questions
                                .iter()
                                .map(|q| q.id.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    })?,
                None if question.questions.len() == 1 => &question.questions[0],
                None => {
                    return Err(format!(
                        "Aurora asked {} questions; say which one each answer is for.",
                        question.questions.len()
                    ))
                }
            };

            let mut ids = Vec::new();
            for wanted in &choice.choices {
                match option_id(target, wanted) {
                    Some(id) => ids.push(id),
                    None => {
                        return Err(format!(
                            "{wanted:?} is not an option of {:?}. Its options are: {}. \
                             For an answer of your own, pass it as text.",
                            target.id,
                            target
                                .options
                                .iter()
                                .map(|o| format!("{} ({})", o.id, o.label))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ))
                    }
                }
            }
            if ids.len() > 1 && !target.allow_multiple {
                return Err(format!(
                    "{:?} takes one choice, and {} were given.",
                    target.id,
                    ids.len()
                ));
            }
            let text = choice.text.clone().filter(|text| !text.trim().is_empty());
            if ids.is_empty() && text.is_none() {
                return Err(format!(
                    "The answer for {:?} has no choice and no text.",
                    target.id
                ));
            }
            picked.retain(|(id, _, _)| id != &target.id);
            picked.push((target.id.clone(), ids, text));
        }
    }

    let mut summary = Vec::new();
    let responses: Vec<Value> = question
        .questions
        .iter()
        .map(|q| {
            let answer = picked.iter().find(|(id, _, _)| *id == q.id).and_then(|(_, ids, text)| {
                // `describeAnswer`: the labels, then the free text, joined.
                let mut parts: Vec<String> = ids
                    .iter()
                    .map(|id| {
                        q.options
                            .iter()
                            .find(|o| &o.id == id)
                            .map(|o| o.label.clone())
                            .unwrap_or_else(|| id.clone())
                    })
                    .collect();
                if let Some(text) = text {
                    parts.push(text.trim().to_string());
                }
                (!parts.is_empty()).then(|| parts.join(", "))
            });
            summary.push(format!(
                "{}: {}",
                q.id,
                answer.as_deref().unwrap_or(if skipped { "skipped" } else { "not answered" })
            ));
            json!({ "id": q.id, "prompt": q.prompt, "answer": answer })
        })
        .collect();

    let content = json!({ "skipped": skipped, "responses": responses }).to_string();
    let ui_answers: Vec<Value> = picked
        .iter()
        .map(|(id, ids, text)| {
            let mut answer = json!({ "questionId": id, "selectedIds": ids });
            if let Some(text) = text {
                answer["otherText"] = json!(text);
            }
            answer
        })
        .collect();
    let ui_result = json!({ "skipped": skipped, "answers": ui_answers });
    Ok((content, ui_result, summary))
}

/// Path of a task's waiting answer.
pub fn answer_path(inbox: &Inbox, task_id: &str) -> PathBuf {
    inbox.dir().join(format!("{task_id}{ANSWER_SUFFIX}"))
}

/// Answer the question a task is waiting on.
///
/// Checked against the question in the transcript before anything is
/// written, so a wrong option id fails here, where the caller can fix it,
/// rather than reaching the model. Then waits up to `confirm` for the turn to
/// take it (its result line in the transcript).
pub fn answer(
    inbox: &Inbox,
    task_id: &str,
    choices: &[AnswerChoice],
    skipped: bool,
    confirm: Duration,
) -> Result<Answered, String> {
    let events = transcript::read_all(inbox, task_id);
    if events.iter().any(|event| matches!(event, TaskEvent::Result { .. })) {
        return Err(format!("Task {task_id} has already ended, so nothing is waiting for an answer."));
    }
    let Some(question) = pending(&events) else {
        return Err(format!("Task {task_id} is not waiting on a question right now."));
    };
    let (content, ui_result, summary) = build_result(&question, choices, skipped)?;

    let file = AnswerFile {
        version: ANSWER_FORMAT_VERSION,
        tool_use_id: question.tool_use_id.clone(),
        content,
        ui_result,
        question_ids: question.questions.iter().map(|q| q.id.clone()).collect(),
        answered_at: chrono::Utc::now().to_rfc3339(),
    };
    write_answer(inbox, task_id, &file).map_err(|error| format!("The answer could not be written: {error}"))?;

    let deadline = Instant::now() + confirm;
    let confirmed = loop {
        let now = transcript::read_all(inbox, task_id);
        let taken = now.iter().any(|event| {
            matches!(event, TaskEvent::ToolResult { tool_use_id, .. } if *tool_use_id == question.tool_use_id)
        });
        if taken {
            break true;
        }
        if Instant::now() >= deadline {
            break false;
        }
        std::thread::sleep(Duration::from_millis(150));
    };

    Ok(Answered { question, summary, confirmed })
}

/// Write-then-rename, like a request: the watcher sees a whole file or none.
fn write_answer(inbox: &Inbox, task_id: &str, file: &AnswerFile) -> std::io::Result<()> {
    fs::create_dir_all(inbox.dir())?;
    let path = answer_path(inbox, task_id);
    let temp = path.with_extension("json.tmp");
    {
        let mut out = fs::File::create(&temp)?;
        out.write_all(serde_json::to_string(file)?.as_bytes())?;
        out.sync_all()?;
    }
    // A second answer before the first was taken replaces it: the later one
    // is what the caller means now.
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    fs::rename(&temp, &path)
}

/// Take a waiting answer: read it and remove the file. `None` when there is
/// none, or it cannot be read (it is then removed, so it is not retried
/// forever).
pub fn take_answer(inbox: &Inbox, task_id: &str) -> Option<AnswerFile> {
    let path = answer_path(inbox, task_id);
    let text = fs::read_to_string(&path).ok()?;
    let _ = fs::remove_file(&path);
    serde_json::from_str::<AnswerFile>(&text)
        .ok()
        .filter(|file| file.version == ANSWER_FORMAT_VERSION)
}

/// Task ids with an answer waiting.
pub fn waiting_answers(inbox: &Inbox) -> Vec<String> {
    let Ok(entries) = fs::read_dir(inbox.dir()) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .strip_suffix(ANSWER_SUFFIX)
                .map(str::to_string)
        })
        .collect();
    ids.sort();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(id: &str, input: Value) -> TaskEvent {
        TaskEvent::Tool { tool_use_id: id.to_string(), name: ASK_TOOL.to_string(), input }
    }

    fn policy_question() -> Value {
        json!({
            "title": "Resolve destructive-confirmation policy",
            "questions": [{
                "id": "confirmation_policy",
                "prompt": "Which rule should the v5 implementation follow?",
                "options": [
                    { "id": "always", "label": "Ask every time" },
                    { "id": "once", "label": "Ask once per session" }
                ]
            }]
        })
    }

    #[test]
    fn an_unanswered_call_is_the_open_question() {
        let events = vec![ask("call-1", policy_question())];
        let open = pending(&events).expect("waiting");
        assert_eq!(open.tool_use_id, "call-1");
        assert_eq!(open.title.as_deref(), Some("Resolve destructive-confirmation policy"));
        assert_eq!(open.questions[0].options.len(), 2, "the options arrive whole");
    }

    #[test]
    fn an_answered_or_ended_run_has_no_open_question() {
        let answered = vec![
            ask("call-1", policy_question()),
            TaskEvent::ToolResult {
                tool_use_id: "call-1".to_string(),
                name: ASK_TOOL.to_string(),
                ok: true,
                content: "{}".to_string(),
                truncated_from: None,
            },
        ];
        assert!(pending(&answered).is_none());

        let ended = vec![
            ask("call-1", policy_question()),
            TaskEvent::Result {
                subtype: super::super::super::task::ResultKind::Success,
                result: None,
                error: None,
                duration_ms: 1,
                num_turns: 1,
            },
        ];
        assert!(pending(&ended).is_none());
    }

    #[test]
    fn options_written_as_bare_strings_get_the_cards_ids() {
        let questions = normalise(&json!({
            "questions": [{ "question": "Which?", "choices": ["Red", "Blue"] }]
        }));
        assert_eq!(questions[0].id, "q1");
        assert_eq!(questions[0].options[1], QuestionOption { id: "opt2".into(), label: "Blue".into() });
    }

    #[test]
    fn a_choice_by_label_builds_the_cards_envelope() {
        let question = pending(&[ask("call-1", policy_question())]).unwrap();
        let (content, ui, summary) = build_result(
            &question,
            &[AnswerChoice { question: None, choices: vec!["ask every time".into()], text: None }],
            false,
        )
        .expect("valid");
        let parsed: Value = serde_json::from_str(&content).unwrap();
        assert_eq!(parsed["skipped"], false);
        assert_eq!(parsed["responses"][0]["id"], "confirmation_policy");
        assert_eq!(parsed["responses"][0]["answer"], "Ask every time");
        assert_eq!(ui["answers"][0]["selectedIds"][0], "always");
        assert_eq!(summary, vec!["confirmation_policy: Ask every time".to_string()]);
    }

    #[test]
    fn free_text_is_added_after_the_labels() {
        let question = pending(&[ask("call-1", policy_question())]).unwrap();
        let (content, ui, _) = build_result(
            &question,
            &[AnswerChoice {
                question: Some("confirmation_policy".into()),
                choices: vec!["once".into()],
                text: Some("but never for git push".into()),
            }],
            false,
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&content).unwrap();
        assert_eq!(parsed["responses"][0]["answer"], "Ask once per session, but never for git push");
        assert_eq!(ui["answers"][0]["otherText"], "but never for git push");
    }

    #[test]
    fn a_wrong_option_is_refused_with_the_real_ones() {
        let question = pending(&[ask("call-1", policy_question())]).unwrap();
        let error = build_result(
            &question,
            &[AnswerChoice { question: None, choices: vec!["sometimes".into()], text: None }],
            false,
        )
        .expect_err("refused");
        assert!(error.contains("always (Ask every time)"));
    }

    #[test]
    fn two_choices_on_a_single_choice_question_are_refused() {
        let question = pending(&[ask("call-1", policy_question())]).unwrap();
        let error = build_result(
            &question,
            &[AnswerChoice { question: None, choices: vec!["always".into(), "once".into()], text: None }],
            false,
        )
        .expect_err("refused");
        assert!(error.contains("one choice"));
    }

    #[test]
    fn a_skip_answers_nothing() {
        let question = pending(&[ask("call-1", policy_question())]).unwrap();
        let (content, ui, _) = build_result(&question, &[], true).unwrap();
        let parsed: Value = serde_json::from_str(&content).unwrap();
        assert_eq!(parsed["skipped"], true);
        assert!(parsed["responses"][0]["answer"].is_null());
        assert_eq!(ui["answers"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn several_questions_need_their_ids() {
        let question = pending(&[ask(
            "call-1",
            json!({ "questions": [
                { "id": "a", "prompt": "A?", "options": [{ "id": "y", "label": "Yes" }] },
                { "id": "b", "prompt": "B?", "options": [{ "id": "n", "label": "No" }] }
            ]}),
        )])
        .unwrap();
        let error = build_result(
            &question,
            &[AnswerChoice { question: None, choices: vec!["y".into()], text: None }],
            false,
        )
        .expect_err("ambiguous");
        assert!(error.contains("2 questions"));
    }

    #[test]
    fn an_answer_file_is_taken_once() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        let file = AnswerFile {
            version: ANSWER_FORMAT_VERSION,
            tool_use_id: "call-1".into(),
            content: "{}".into(),
            ui_result: json!({}),
            question_ids: vec!["q1".into()],
            answered_at: "now".into(),
        };
        write_answer(&inbox, "t1", &file).unwrap();
        assert_eq!(waiting_answers(&inbox), vec!["t1".to_string()]);
        assert_eq!(take_answer(&inbox, "t1").unwrap().tool_use_id, "call-1");
        assert!(take_answer(&inbox, "t1").is_none());
    }
}
