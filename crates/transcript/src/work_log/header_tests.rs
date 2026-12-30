//! `arrival.test.ts`, `card-speed.test.ts` and the header's words.

use super::*;
use crate::work_log::model::{build_rows, Event, Placement};
use crate::work_log::split::split_turn;

#[test]
fn a_call_still_streaming_or_just_started_arrives() {
    let now = 1_000_000;
    assert!(is_arriving(None, true, now));
    assert!(is_arriving(Some(now - 100), true, now));
    assert!(!is_arriving(Some(now - ARRIVAL_WINDOW_MS - 1), true, now));
    // Reopening a chat replays nothing.
    assert!(!is_arriving(None, false, now));
    assert!(!is_arriving(Some(now), false, now));
}

fn tool(id: &str, name: &str) -> Event {
    Event::Tool(Call {
        id: id.into(),
        tool: name.into(),
        ..Call::default()
    })
}

fn thought(id: &str) -> Event {
    Event::Thinking {
        id: id.into(),
        text: "hm".into(),
        started_ms: None,
        duration_ms: None,
    }
}

fn text(id: &str) -> Event {
    Event::Content {
        id: id.into(),
        text: "Checking the next file.".into(),
    }
}

fn inline_canvas(id: &str) -> Event {
    let call = Call {
        id: id.into(),
        tool: "present_artifact".into(),
        ..Call::default()
    };
    Event::Canvas(call, Some(Placement::Inline))
}

fn request(events: usize, output_tokens: u32, ms: u64) -> Request {
    Request {
        events,
        output_tokens,
        ms,
        estimated: false,
    }
}

fn speeds_of(events: Vec<Event>, requests: &[Request]) -> Vec<Option<f64>> {
    let ids: Vec<String> = events
        .iter()
        .map(|event| match event {
            Event::Content { id, .. }
            | Event::Thinking { id, .. }
            | Event::Chapter { id, .. }
            | Event::Note { id, .. } => id.clone(),
            Event::Tool(call) | Event::Canvas(call, _) => call.id.clone(),
        })
        .collect();
    let rows = build_rows(events);
    let parts = split_turn(&rows);
    card_speeds(&rows, &parts, &ids, requests)
        .into_iter()
        .map(|speed| speed.map(|s| s.tokens_per_second))
        .collect()
}

#[test]
fn a_cards_tokens_over_its_requests_time_without_the_answers() {
    let events = vec![
        thought("th1"),
        tool("c1", "file_read"),
        text("n1"),
        tool("c2", "shell_execute"),
        text("answer"),
    ];
    let requests = [
        request(2, 200, 2_000),
        request(4, 600, 6_000),
        request(5, 1_000, 4_000),
    ];
    assert_eq!(speeds_of(events, &requests), [Some(100.0)]);
}

#[test]
fn each_card_has_its_own_requests_and_a_question_belongs_to_neither() {
    let events = vec![
        tool("c1", "file_read"),
        text("ask"),
        tool("q1", "ask_question"),
        thought("th2"),
        tool("c2", "file_write"),
    ];
    let requests = [
        request(1, 300, 3_000),
        request(3, 100, 1_000),
        request(5, 500, 2_000),
    ];
    assert_eq!(speeds_of(events, &requests), [Some(100.0), Some(250.0)]);
}

#[test]
fn a_request_reaching_into_two_cards_counts_for_the_first() {
    let events = vec![
        tool("c1", "file_read"),
        tool("c2", "grep"),
        inline_canvas("a1"),
        tool("c3", "file_edit"),
    ];
    let requests = [request(1, 200, 2_000), request(4, 800, 8_000)];
    assert_eq!(speeds_of(events, &requests), [Some(100.0), None]);
}

#[test]
fn unfinished_short_and_missing_requests_give_no_figure() {
    let two = || vec![tool("c1", "file_read"), tool("c2", "shell_execute")];
    assert_eq!(speeds_of(two(), &[request(1, 300, 3_000)]), [Some(100.0)]);
    let one = || vec![tool("c1", "file_read")];
    assert_eq!(speeds_of(one(), &[request(1, 40, 600)]), [None]);
    assert_eq!(speeds_of(one(), &[]), [None]);
}

#[test]
fn an_estimate_in_any_count_marks_the_figure() {
    let rows = build_rows([tool("c1", "file_read"), tool("c2", "file_read")]);
    let parts = split_turn(&rows);
    let mut second = request(2, 100, 1_000);
    second.estimated = true;
    let speeds = card_speeds(
        &rows,
        &parts,
        &["c1".into(), "c2".into()],
        &[request(1, 100, 1_000), second],
    );
    let speed = speeds[0].expect("a figure");
    assert_eq!((speed.tokens_per_second, speed.estimated), (100.0, true));
    assert_eq!(speed.words(), "~100 tok/s");
}

#[test]
fn words_and_spans_read_as_today() {
    assert_eq!(worked(20), "<0.1s");
    assert_eq!(worked(400), "0.4s");
    assert_eq!(worked(505_000), "8m 25s");
    assert_eq!(worked(3_600_000), "1h");
    let tally = Tally {
        thoughts: 1,
        calls: 144,
        reads: 29,
        ..Tally::default()
    };
    assert_eq!(tally_line(&tally), "1 thought · 144 calls · 29 files read");
}

/// Alvan, 2026-12-29: "it could show quietly … if we need to see we can expand it".
#[test]
fn a_command_row_names_the_shell_and_never_the_command() {
    let call = |tool: &str, args: &str| Call {
        tool: tool.into(),
        args: args.into(),
        summary: "ls -la docs".into(),
        ..Call::default()
    };
    assert_eq!(detail(&call("shell_execute", r#"{"command":"ls -la docs","shell":"bash"}"#)), "bash");
    assert_eq!(detail(&call("shell_spawn", r#"{"command":"pnpm dev","shell":"pwsh"}"#)), "pwsh");
    // The shell has not come yet, or was not named.
    assert_eq!(detail(&call("shell_execute", r#"{"command":"ls -la docs"}"#)), "");
    assert_eq!(detail(&call("terminal", r#"{"command":"pnpm dev"}"#)), "");
}

#[test]
fn arguments_are_read_while_they_arrive() {
    let args = r#"{"path": "src\\a\\mod.rs", "command": "cargo te"#;
    assert_eq!(argument(args, "path").as_deref(), Some("src\\a\\mod.rs"));
    assert_eq!(argument(args, "command"), None);
    let call = Call {
        id: "1".into(),
        tool: "file_read".into(),
        args: args.into(),
        ..Call::default()
    };
    assert_eq!(title(&call), "Read");
    assert_eq!(detail(&call), "mod.rs");
    let rows = build_rows([Event::Tool(call)]);
    assert_eq!(now_doing(&rows, &[0]), "Reading mod.rs");
}

#[test]
fn a_turn_with_nothing_yet_says_working_once() {
    assert_eq!(super::now_doing(&[], &[]), "");
}

#[test]
fn a_read_says_how_much_it_read() {
    let read = |result: &str| Call {
        id: "c".into(),
        tool: "file_read".into(),
        label: "Read".into(),
        summary: String::new(),
        args: "{}".into(),
        args_complete: true,
        output: "".into(),
        result: Some(result.into()),
        error: None,
        failed: false,
        running: false,
        started_ms: None,
        ended_ms: None,
    };
    let one = read(r#"{"path":"lib/preview_mode.dart","content":"x","lines":77}"#);
    assert_eq!(detail(&one), "preview_mode.dart \u{00b7} 77 lines");
    // As the engine answers for one file: what was read of it, not all of it.
    let part = read(r#"{"path":"src/Roll.cpp","content":"  12\ta\n  13\tb","totalLines":1103,"success":true}"#);
    assert_eq!(detail(&part), "Roll.cpp \u{00b7} 2 lines");
    let several = read(r#"{"files":[{"path":"a","lines":300},{"path":"b","lines":96},{"path":"c","error":"not found"}]}"#);
    assert_eq!(detail(&several), "3 files \u{00b7} 396 lines \u{00b7} 1 failed");
}
