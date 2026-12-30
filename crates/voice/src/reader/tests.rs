//! Reading a made-up turn, with no sound.

use std::sync::Arc;

use aurora_chat_model::{ToolCall, ToolStatus};

use super::*;
use crate::settings::SpeechSettings;

fn reader() -> Reader {
    let saved = r#"{"state":{"enabled":true,"voiceFolder":"C:/made-up"},"version":0}"#;
    let mut reader = Reader::default();
    reader.set_settings(ReadAloudSettings::from_saved(Some(saved), &SpeechSettings::default()));
    reader.set_open_chat(Some("a".into()));
    reader
}

fn started() -> ChatEvent {
    ChatEvent::TurnStarted { chat_id: "a".into(), turn_id: "t".into(), started_at: 0 }
}

fn words(markdown: &str) -> ChatEvent {
    let item = Item::Assistant { id: "w".into(), markdown: markdown.into() };
    ChatEvent::ItemUpsert { chat_id: "a".into(), item }
}

fn delta(text: &str) -> ChatEvent {
    ChatEvent::TextDelta { chat_id: "a".into(), item_id: "w".into(), text: text.into() }
}

fn chapter(title: &str) -> ChatEvent {
    let call = ToolCall {
        tool: CHAPTER_TOOL.into(),
        args: Arc::from(format!(r#"{{"title":"{title}"}}"#)),
        args_complete: true,
        ..ToolCall::default()
    };
    let item = Item::Tool {
        id: "c".into(),
        name: "Chapter".into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(call),
    };
    ChatEvent::ItemUpsert { chat_id: "a".into(), item }
}

/// Everything that would be spoken, taken one sentence at a time.
fn drain(reader: &mut Reader) -> Vec<String> {
    let mut said = Vec::new();
    while let Some(say) = reader.next() {
        said.push(say.args["text"].as_str().unwrap().to_string());
        reader.spoken(&say, Ok(())).unwrap();
    }
    said
}

#[test]
fn reads_the_words_and_chapter_titles_in_order() {
    let mut r = reader();
    r.event(&started());
    r.event(&words("Looking "));
    r.event(&delta("now"));
    r.event(&chapter("Fix it"));
    r.event(&chapter("Fix it"));
    r.event(&ChatEvent::TextDelta { chat_id: "a".into(), item_id: "thought".into(), text: "secret. ".into() });
    assert_eq!(drain(&mut r), ["Looking now.", "Fix it."]);
}

#[test]
fn a_retry_does_not_say_a_sentence_twice() {
    let mut r = reader();
    r.event(&started());
    r.event(&words("One. Two. Thr"));
    r.event(&words(""));
    r.event(&delta("One. Two. Three. "));
    assert_eq!(drain(&mut r), ["One.", "Two.", "Three."]);
}

#[test]
fn stop_and_leaving_the_chat_keep_the_rest_of_the_turn_quiet() {
    let mut r = reader();
    r.event(&started());
    r.event(&words("One. "));
    let say = r.next().unwrap();
    r.silence();
    assert!(r.take_stop());
    assert_eq!(r.spoken(&say, Ok(())), Ok(None), "made before the stop: not played");
    r.event(&delta("Two. "));
    assert!(drain(&mut r).is_empty());
    // The next turn is read again, until the reader looks elsewhere.
    r.event(&started());
    r.event(&words("Three. "));
    r.set_open_chat(Some("b".into()));
    assert!(drain(&mut r).is_empty());
}

#[test]
fn another_chat_is_never_read_and_a_failure_ends_the_reading() {
    let mut r = reader();
    r.set_open_chat(Some("b".into()));
    r.event(&started());
    r.event(&words("Not this one. "));
    assert!(r.next().is_none());
    r.sample("heart");
    let say = r.next().unwrap();
    assert!(say.args["text"].as_str().unwrap().starts_with("Hi, I'm heart."));
    assert_eq!(r.spoken::<()>(&say, Err("no voice".into())), Err("no voice".into()));
    assert!(!r.speaking());
}

#[test]
fn nothing_more_is_made_while_eight_seconds_wait_to_be_heard() {
    let mut r = reader();
    r.event(&started());
    r.event(&words("One. Two. "));
    r.set_ahead(9.0);
    assert!(r.next().is_none());
    r.set_ahead(3.0);
    assert!(r.next().is_some());
}
