//! A turn as the rows today's window draws it: consecutive calls are one run,
//! filler text is nothing, and `chapter` and `present_artifact` stand alone
//! (`timeline.ts` `buildRows`). Pure: no drawing.

use std::sync::Arc;

/// Where a canvas is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Inline,
    Dock,
}

/// One tool call, for its step.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Call {
    /// The engine's item id; also the key of what the reader opened.
    pub id: String,
    /// The tool's own name (`file_edit`).
    pub tool: String,
    /// The words the engine gives the row ("Run").
    pub label: String,
    pub summary: String,
    pub args: Arc<str>,
    pub args_complete: bool,
    pub output: Arc<str>,
    pub result: Option<Arc<str>>,
    pub error: Option<Arc<str>>,
    pub failed: bool,
    pub running: bool,
    pub started_ms: Option<i64>,
    pub ended_ms: Option<i64>,
}

/// What is not a call, a thought or words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// A background command ended and the agent was told.
    BackgroundEnded,
    AgentReport,
    /// Aurora's own words about the run: something the person should know.
    Notice,
    Compaction,
    /// What the person wrote while the turn ran.
    Said,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Content {
        id: String,
        text: String,
    },
    Thinking {
        id: String,
        text: String,
        started_ms: Option<i64>,
        duration_ms: Option<i64>,
    },
    Tools {
        id: String,
        calls: Vec<Call>,
    },
    /// A `present_artifact` call. `side` is `None` while the arguments have not
    /// said where it goes.
    Canvas {
        id: String,
        call: Call,
        side: Option<Placement>,
    },
    Chapter {
        id: String,
        title: String,
    },
    Note {
        id: String,
        kind: NoteKind,
        title: String,
        text: Arc<str>,
    },
}

impl Row {
    pub fn id(&self) -> &str {
        match self {
            Row::Content { id, .. }
            | Row::Thinking { id, .. }
            | Row::Tools { id, .. }
            | Row::Canvas { id, .. }
            | Row::Chapter { id, .. }
            | Row::Note { id, .. } => id,
        }
    }
}

/// Whitespace, dots and dashes say nothing; models put them between calls.
pub fn is_silent_text(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_whitespace() || matches!(c, '.' | '…' | '-' | '–' | '—' | '_' | '*'))
}

fn is_dots_line(line: &str) -> bool {
    line.chars().all(|c| c.is_whitespace() || c == '.' || c == '…')
        && line.chars().any(|c| c == '.' || c == '…')
}

/// Drop blank and dots-only lines at both ends of a reply.
pub fn trim_filler(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let filler = |line: &&str| line.trim().is_empty() || is_dots_line(line);
    let start = lines.iter().position(|line| !filler(line));
    let Some(start) = start else {
        return String::new();
    };
    let end = lines.iter().rposition(|line| !filler(line)).unwrap_or(start);
    lines[start..=end].join("\n")
}

/// One thing the model did, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Content {
        id: String,
        text: String,
    },
    Thinking {
        id: String,
        text: String,
        started_ms: Option<i64>,
        duration_ms: Option<i64>,
    },
    Tool(Call),
    Canvas(Call, Option<Placement>),
    Chapter {
        id: String,
        title: String,
    },
    Note {
        id: String,
        kind: NoteKind,
        title: String,
        text: Arc<str>,
    },
}

/// A turn's events as rows.
pub fn build_rows(events: impl IntoIterator<Item = Event>) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let mut run: Vec<Call> = Vec::new();
    let flush = |rows: &mut Vec<Row>, run: &mut Vec<Call>| {
        if let Some(first) = run.first() {
            let id = format!("tools-{}", first.id);
            rows.push(Row::Tools {
                id,
                calls: std::mem::take(run),
            });
        }
    };
    for event in events {
        match event {
            // Neither silent call nor filler text splits a run.
            Event::Tool(call) if call.tool == "TaskList" => {}
            Event::Tool(call) => run.push(call),
            Event::Content { ref text, .. } if is_silent_text(text) => {}
            other => {
                flush(&mut rows, &mut run);
                rows.push(match other {
                    Event::Content { id, text } => Row::Content {
                        id,
                        text: trim_filler(&text),
                    },
                    Event::Thinking {
                        id,
                        text,
                        started_ms,
                        duration_ms,
                    } => Row::Thinking {
                        id,
                        text,
                        started_ms,
                        duration_ms,
                    },
                    Event::Canvas(call, side) => Row::Canvas {
                        id: format!("artifact-{}", call.id),
                        call,
                        side,
                    },
                    Event::Chapter { id, title } => Row::Chapter { id, title },
                    Event::Note {
                        id,
                        kind,
                        title,
                        text,
                    } => Row::Note {
                        id,
                        kind,
                        title,
                        text,
                    },
                    Event::Tool(_) => unreachable!("handled above"),
                });
            }
        }
    }
    flush(&mut rows, &mut run);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filler_between_calls_does_not_split_a_run() {
        let call = |id: &str, tool: &str| {
            Event::Tool(Call {
                id: id.into(),
                tool: tool.into(),
                ..Call::default()
            })
        };
        let filler = Event::Content {
            id: "f".into(),
            text: "\n...\n".into(),
        };
        let rows = build_rows([
            call("a", "file_read"),
            filler,
            call("s", "TaskList"),
            call("b", "file_read"),
        ]);
        assert!(matches!(&rows[..], [Row::Tools { calls, .. }] if calls.len() == 2));
        assert_eq!(trim_filler("\n. . .\nwords\n\n"), "words");
    }
}
