//! `split_turn` gives what the real `splitTurn` gives, over 1,500 made-up turns
//! (`tests/gen-split.mjs` ran today's code to write the file).

use super::*;
use crate::work_log::model::Call;

const EXPECTED: &str = include_str!("../../tests/split-expected.tsv");

fn row(text: &str) -> Row {
    let mut fields = text.splitn(3, ':');
    let (kind, id, extra) = (
        fields.next().unwrap_or_default(),
        fields.next().unwrap_or_default().to_string(),
        fields.next().unwrap_or_default(),
    );
    let call = |id: String, tool: &str| Call {
        id,
        tool: tool.into(),
        ..Call::default()
    };
    let note = |kind| Row::Note {
        id: id.clone(),
        kind,
        title: String::new(),
        text: "x".into(),
    };
    let count = || extra.parse::<usize>().expect("a length");
    match kind {
        "content" => Row::Content {
            id,
            text: "r".repeat(count()),
        },
        "emoji" => Row::Content {
            id,
            text: "🎉".repeat(count()),
        },
        "thinking" => Row::Thinking {
            id,
            text: "hm".into(),
            started_ms: None,
            duration_ms: None,
        },
        "tools" => Row::Tools {
            calls: extra
                .split(',')
                .enumerate()
                .map(|(i, tool)| call(format!("{id}-{i}"), tool))
                .collect(),
            id,
        },
        "artifact" => Row::Canvas {
            call: call(format!("{id}-call"), "present_artifact"),
            side: match extra {
                "inline" => Some(Placement::Inline),
                "dock" => Some(Placement::Dock),
                _ => None,
            },
            id,
        },
        "chapter" => Row::Chapter {
            id,
            title: "t".into(),
        },
        "agent_report" => note(NoteKind::AgentReport),
        "process_beat" => note(NoteKind::BackgroundEnded),
        "notice" => note(NoteKind::Notice),
        "compaction" => note(NoteKind::Compaction),
        other => panic!("unknown row {other}"),
    }
}

#[test]
fn equals_today_s_split_turn() {
    let mut turns = 0;
    for line in EXPECTED.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let rows: Vec<Row> = fields[0].split(';').map(row).collect();
        let parts = split_turn(&rows);
        let outline: Vec<String> = parts
            .iter()
            .map(|part| match part {
                Part::Card { work, closed, .. } => format!(
                    "[{}]{}",
                    work.iter()
                        .map(|&at| rows[at].id())
                        .collect::<Vec<_>>()
                        .join(" "),
                    if *closed { "!" } else { "" }
                ),
                Part::Row(at) => rows[*at].id().to_string(),
            })
            .collect();
        assert_eq!(outline.join(" "), fields[1], "turn {turns}: {}", fields[0]);
        let tallies: Vec<String> = parts
            .iter()
            .filter_map(|part| match part {
                Part::Card { tally: t, .. } => Some(format!(
                    "{}/{}/{}/{}/{}",
                    t.thoughts,
                    t.calls,
                    t.reads,
                    t.commands,
                    t.first_call.as_deref().unwrap_or("-")
                )),
                Part::Row(_) => None,
            })
            .collect();
        assert_eq!(tallies.join(" "), fields.get(2).copied().unwrap_or(""));
        turns += 1;
    }
    assert_eq!(turns, 1500);
}
