//! `split-turn.test.ts`, case for case. The same turns are also compared with
//! the real `splitTurn` in `tests/split_parity.rs`.

use super::*;
use crate::work_log::model::Call;

fn text(id: &str, body: &str) -> Row {
    Row::Content {
        id: id.into(),
        text: body.into(),
    }
}

fn words(id: &str) -> Row {
    text(id, "words")
}

fn long_text(id: &str) -> Row {
    text(id, &"r".repeat(LONG_TEXT))
}

fn thought(id: &str) -> Row {
    Row::Thinking {
        id: id.into(),
        text: "hm".into(),
        started_ms: None,
        duration_ms: None,
    }
}

fn tools(id: &str, names: &[&str]) -> Row {
    Row::Tools {
        id: id.into(),
        calls: names
            .iter()
            .enumerate()
            .map(|(i, name)| Call {
                id: format!("{id}-{i}"),
                tool: (*name).into(),
                ..Call::default()
            })
            .collect(),
    }
}

fn beat(id: &str) -> Row {
    Row::Note {
        id: id.into(),
        kind: NoteKind::BackgroundEnded,
        title: String::new(),
        text: "server stopped".into(),
    }
}

fn notice(id: &str) -> Row {
    Row::Note {
        id: id.into(),
        kind: NoteKind::Notice,
        title: String::new(),
        text: "Output limit reached".into(),
    }
}

fn canvas(id: &str, side: Option<Placement>) -> Row {
    Row::Canvas {
        id: id.into(),
        call: Call {
            id: format!("{id}-call"),
            tool: "present_artifact".into(),
            ..Call::default()
        },
        side,
    }
}

const INLINE: Option<Placement> = Some(Placement::Inline);
const DOCK: Option<Placement> = Some(Placement::Dock);

fn outline(rows: &[Row]) -> Vec<String> {
    split_turn(rows)
        .iter()
        .map(|part| match part {
            Part::Card { work, .. } => format!(
                "[{}]",
                work.iter()
                    .map(|&at| rows[at].id())
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
            Part::Row(at) => rows[*at].id().to_string(),
        })
        .collect()
}

fn closed(rows: &[Row]) -> Vec<bool> {
    split_turn(rows)
        .iter()
        .filter_map(|part| match part {
            Part::Card { closed, .. } => Some(*closed),
            Part::Row(_) => None,
        })
        .collect()
}

fn first_card(rows: &[Row]) -> (Vec<usize>, Tally) {
    split_turn(rows)
        .into_iter()
        .find_map(|part| match part {
            Part::Card { work, tally, .. } => Some((work, tally)),
            Part::Row(_) => None,
        })
        .expect("a card")
}

fn ids(rows: &[Row]) -> HashSet<String> {
    first_card(rows)
        .0
        .iter()
        .map(|&at| rows[at].id().to_string())
        .collect()
}

#[test]
fn hand_over_names_the_rows_that_waited_below_and_moved_in() {
    let before = vec![tools("t1", &["file_read"]), text("narrate", "Running.")];
    let mut after = before.clone();
    after.push(tools("t2", &["shell_execute"]));
    assert_eq!(outline(&before), ["[t1]", "narrate"]);
    assert_eq!(handed_over(&ids(&before), &after, &first_card(&after).0), [1]);

    // Only a step arrives: nothing.
    let before = vec![tools("t1", &["file_read"]), thought("th")];
    let mut after = before.clone();
    after.push(tools("t2", &["grep"]));
    assert!(handed_over(&ids(&before), &after, &first_card(&after).0).is_empty());

    // Every row that waited, a notice included.
    let before = vec![tools("t1", &["file_read"]), words("a"), notice("n")];
    let mut after = before.clone();
    after.push(thought("th"));
    assert_eq!(
        handed_over(&ids(&before), &after, &first_card(&after).0),
        [1, 2]
    );
}

#[test]
fn a_turn_with_no_work_has_no_card() {
    assert_eq!(outline(&[words("a"), words("b")]), ["a", "b"]);
}

#[test]
fn narration_goes_inside_and_the_last_text_below() {
    let rows = [
        words("intro"),
        tools("t1", &["file_read"]),
        words("narrate"),
        thought("th"),
        tools("t2", &["grep"]),
        words("answer"),
    ];
    assert_eq!(outline(&rows), ["[intro t1 narrate th t2]", "answer"]);
}

#[test]
fn a_dock_canvas_is_a_step_and_counts_as_a_call() {
    let rows = [
        tools("t1", &["file_read"]),
        canvas("art", DOCK),
        words("here"),
    ];
    assert_eq!(outline(&rows), ["[t1 art]", "here"]);
    let (_, tally) = first_card(&[canvas("art", DOCK), tools("t1", &["file_read"])]);
    assert_eq!((tally.calls, tally.first_call.as_deref()), (2, Some("art-call")));
}

#[test]
fn an_inline_canvas_is_part_of_the_answer_and_ends_the_card() {
    let rows = [
        tools("guide", &["canvas_guidelines"]),
        words("before"),
        canvas("art", INLINE),
        words("answer"),
    ];
    assert_eq!(outline(&rows), ["[guide]", "before", "art", "answer"]);
    assert_eq!(closed(&rows), [true]);

    let rows = [
        tools("t1", &["grep"]),
        canvas("art", INLINE),
        thought("th"),
        tools("t2", &["file_read"]),
        words("answer"),
    ];
    assert_eq!(outline(&rows), ["[t1]", "art", "[th t2]", "answer"]);
    assert_eq!(closed(&rows), [true, false]);

    assert_eq!(
        outline(&[canvas("art", INLINE), words("answer")]),
        ["art", "answer"]
    );
    let rows = [
        tools("t1", &["grep"]),
        canvas("one", INLINE),
        canvas("two", INLINE),
        words("tweak"),
        canvas("again", INLINE),
    ];
    assert_eq!(outline(&rows), ["[t1]", "one", "two", "tweak", "again"]);
    let rows = [
        tools("t1", &["grep"]),
        tools("ask", &["ask_question"]),
        canvas("art", INLINE),
        words("answer"),
    ];
    assert_eq!(outline(&rows), ["[t1]", "ask", "art", "answer"]);
}

#[test]
fn a_canvas_waits_below_while_its_placement_is_unknown() {
    let waiting = [
        tools("t1", &["grep"]),
        words("narrate"),
        canvas("art", None),
    ];
    let known = [tools("t1", &["grep"]), words("narrate"), canvas("art", DOCK)];
    assert_eq!(outline(&waiting), ["[t1]", "narrate", "art"]);
    assert_eq!(closed(&waiting), [false]);
    assert_eq!(outline(&known), ["[t1 narrate art]"]);
    assert_eq!(
        handed_over(&ids(&waiting), &known, &first_card(&known).0),
        [1, 2]
    );
    // It never said, and a later row exists: it docks.
    let rows = [
        tools("t1", &["grep"]),
        canvas("art", None),
        tools("t2", &["grep"]),
    ];
    assert_eq!(outline(&rows), ["[t1 art t2]"]);
}

#[test]
fn an_opening_report_stays_above_the_card() {
    assert_eq!(
        outline(&[beat("beat"), tools("t1", &["shell_execute"])]),
        ["beat", "[t1]"]
    );
}

#[test]
fn the_tally_counts_and_keeps_the_first_call() {
    let (_, t) = first_card(&[
        thought("th"),
        tools("t1", &["file_read", "shell_execute"]),
        tools("t2", &["file_read"]),
    ]);
    assert_eq!((t.thoughts, t.calls, t.reads, t.commands), (1, 3, 2, 1));
    assert_eq!(t.first_call.as_deref(), Some("t1-0"));
}

#[test]
fn a_question_ends_the_card() {
    let rows = [
        tools("t1", &["file_read"]),
        words("short"),
        tools("t2", &["shell_execute"]),
        thought("th"),
        long_text("summary"),
        tools("ask", &["ask_question"]),
        thought("th2"),
        tools("t3", &["TaskCreate"]),
        words("answer"),
    ];
    assert_eq!(
        outline(&rows),
        ["[t1 short t2 th]", "summary", "ask", "[th2 t3]", "answer"]
    );
    assert_eq!(closed(&rows), [true, false]);
    let rows = [
        tools("t1", &["grep"]),
        words("which"),
        tools("ask", &["ask_question"]),
    ];
    assert_eq!(outline(&rows), ["[t1]", "which", "ask"]);
}

#[test]
fn a_long_report_that_work_follows_ends_the_card() {
    let rows = [
        tools("t1", &["shell_execute"]),
        words("short"),
        long_text("report"),
        beat("beat"),
        tools("t2", &["shell_read_output"]),
    ];
    assert_eq!(outline(&rows), ["[t1 short]", "report", "beat", "[t2]"]);
    assert!(closed(&rows)[0]);
    let almost = text("almost", &"x".repeat(LONG_TEXT - 1));
    let rows = [tools("t1", &["grep"]), almost, tools("t2", &["grep"])];
    assert_eq!(outline(&rows), ["[t1 almost t2]"]);
    let rows = [tools("t1", &["grep"]), long_text("answer")];
    assert_eq!(outline(&rows), ["[t1]", "answer"]);
}

#[test]
fn a_run_is_a_question_by_its_first_call() {
    let rows = [
        tools("t1", &["grep"]),
        words("note"),
        tools("mixed", &["TaskUpdate", "ask_question"]),
    ];
    assert_eq!(outline(&rows), ["[t1 note mixed]"]);
}
