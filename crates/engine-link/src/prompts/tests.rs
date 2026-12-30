use super::*;

fn asks(id: &str) -> Value {
    json!({"turnId": "t", "toolUseId": id, "toolName": "delete_path", "input": {"path": "a.txt"}})
}

fn refusal() -> Reply {
    Reply::Approval { turn_id: "t".into(), tool_name: "delete_path".into(), allow: false }
}

fn drawing() -> (Prompts, async_channel::Receiver<PromptEvent>) {
    let (send, receive) = async_channel::unbounded();
    let mut prompts = Prompts::default();
    prompts.draw_on(send);
    (prompts, receive)
}

#[test]
fn until_the_window_says_it_can_ask_the_answer_is_no() {
    let mut prompts = Prompts::default();
    assert_eq!(prompts.approval(Some("c".into()), &asks("k")), Some(refusal()));
    let (mut prompts, receive) = drawing();
    drop(receive);
    assert_eq!(prompts.approval(Some("c".into()), &asks("k")), Some(refusal()));
}

#[test]
fn a_turn_that_is_not_ours_is_refused() {
    let (mut prompts, _receive) = drawing();
    assert_eq!(prompts.approval(None, &asks("k")), Some(refusal()));
}

#[test]
fn an_answer_goes_once_to_the_call_that_asked() {
    let (mut prompts, receive) = drawing();
    assert_eq!(prompts.approval(Some("c".into()), &asks("first")), None);
    assert!(matches!(receive.try_recv(), Ok(PromptEvent::Open { .. })));
    // A later call of the same tool takes the engine's slot: the older card
    // closes and its answer is turned down.
    assert_eq!(prompts.approval(Some("c".into()), &asks("second")), None);
    assert_eq!(receive.try_recv(), Ok(PromptEvent::Closed { chat_id: "c".into(), tool_use_id: "first".into() }));
    assert!(prompts.answer_approval("first", true).is_err());
    let allowed = Reply::Approval { turn_id: "t".into(), tool_name: "delete_path".into(), allow: true };
    assert_eq!(prompts.answer_approval("second", true), Ok(allowed));
    assert!(prompts.answer_approval("second", true).is_err());
}

#[test]
fn closing_a_chat_or_a_turn_refuses_what_is_waiting() {
    let (mut prompts, _receive) = drawing();
    prompts.approval(Some("c".into()), &asks("k"));
    assert!(prompts.refuse(|_, chat| chat == "other").is_empty());
    assert_eq!(prompts.refuse(|turn, _| turn == "t"), vec![refusal()]);
    assert!(prompts.answer_approval("k", true).is_err());
}

#[test]
fn an_answered_question_reads_as_the_window_writes_it() {
    let (mut prompts, _receive) = drawing();
    let payload = json!({"turnId": "t", "toolUseId": "k", "name": "ask_question", "input": {"questions": [
        {"prompt": "Which?", "options": ["Red", {"id": "b", "label": "Blue"}]},
        {"id": "why", "question": "Why?", "choices": [], "multiple": true},
    ]}});
    assert_eq!(prompts.question(Some("c".into()), &payload), None);
    let answers = [QuestionAnswer { question_id: "q1".into(), selected: vec!["opt1".into(), "b".into()], text: " both ".into() }];
    let reply = prompts.answer_questions("k", Some(&answers)).expect("waiting");
    let Reply::Tool { content, is_error, .. } = reply else { panic!("a tool result") };
    assert!(!is_error);
    assert_eq!(content, r#"{"skipped":false,"responses":[{"id":"q1","prompt":"Which?","answer":"Red, Blue, both"},{"id":"why","prompt":"Why?","answer":null}]}"#);
}

#[test]
fn a_question_nothing_can_draw_is_answered_with_what_to_do() {
    let mut prompts = Prompts::default();
    let payload = json!({"turnId": "t", "toolUseId": "k", "name": "ask_question", "input": {"questions": [{"prompt": "?", "options": []}]}});
    let reply = prompts.question(Some("c".into()), &payload);
    assert!(matches!(reply, Some(Reply::Tool { is_error: true, .. })));
}
