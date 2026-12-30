//! The chat's items as what the transcript draws: a person's message, a card of
//! work, or a plain row, turn by turn. Pure, so a reopened chat and a live one
//! give the same list.

use aurora_chat_model::{EventKind, Item, Picture, ToolStatus};

use super::header::{argument, card_speeds, Request, Speed};
use super::model::{build_rows, Call, Event, NoteKind, Placement, Row};
use super::split::{split_turn, Part, Tally};

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    User {
        id: String,
        text: String,
        /// What was sent with it.
        pictures: Vec<Picture>,
        /// When its turn began, and once over, ended (epoch ms).
        started_ms: Option<i64>,
        ended_ms: Option<i64>,
    },
    /// Without work cards: a chapter and the work under it, which scrolls
    /// inside itself and folds as one.
    Section {
        id: String,
        title: String,
        rows: Vec<Row>,
        /// The newest chapter of its turn: open unless the reader says not.
        newest: bool,
        /// Its work is still being done.
        live: bool,
        /// The id of the turn's newest chapter: a later one expires what the
        /// reader chose.
        era: String,
    },
    /// Without work cards: the turn runs and has nothing to show yet.
    Waiting,
    Card {
        /// Stable for the card's whole life: its first row.
        key: String,
        /// The turn's rows that are inside it.
        work: Vec<Row>,
        tally: Tally,
        /// The turn runs and no question or report has ended this card.
        running: bool,
        speed: Option<Speed>,
    },
    Row(Row),
    /// Why the turn failed.
    Error {
        text: String,
    },
}

impl Entry {
    pub fn key(&self) -> String {
        match self {
            Entry::User { id, .. } => format!("u:{id}"),
            Entry::Card { key, .. } => format!("c:{key}"),
            Entry::Row(row) => format!("r:{}", row.id()),
            Entry::Error { .. } => "error".into(),
            Entry::Section { id, .. } => format!("s:{id}"),
            Entry::Waiting => "waiting".into(),
        }
    }
}

/// One turn: the message that opened it, and what came of it.
#[derive(Debug, Default)]
struct Turn<'a> {
    opener: Vec<&'a Item>,
    items: Vec<&'a Item>,
    started_ms: Option<i64>,
}

/// Where each turn starts: the message that opens it has when it started and,
/// once over, ended. A message typed while a turn ran has no end, and on a
/// reopened chat no start either; it stays inside its turn.
fn turns(items: &[Item]) -> Vec<Turn<'_>> {
    // A chat saved before turns were timed: every message opens a turn.
    let timed = items
        .iter()
        .any(|item| matches!(item, Item::User { ended_at: Some(_), .. }));
    let mut turns: Vec<Turn> = vec![Turn::default()];
    // Whether the turn taking items is still open, and when it ended if not.
    let mut open = false;
    let mut ended: Option<i64> = None;
    for item in items {
        match item {
            Item::User {
                started_at,
                ended_at,
                ..
            } => {
                let has_work = turns.last().is_some_and(|t| !t.items.is_empty());
                let typed_while_running = has_work
                    && ended_at.is_none()
                    && match started_at {
                        // Sent while the turn ran (it may have ended since):
                        // it went into it.
                        Some(at) => {
                            let began = turns.last().and_then(|t| t.started_ms);
                            open || (began.is_some_and(|began| *at > began)
                                && ended.is_some_and(|end| *at < end))
                        }
                        None => timed,
                    };
                if has_work && !typed_while_running {
                    turns.push(Turn::default());
                }
                let Some(turn) = turns.last_mut() else {
                    continue;
                };
                if typed_while_running {
                    turn.items.push(item);
                } else {
                    open = ended_at.is_none();
                    ended = *ended_at;
                    turn.started_ms = turn.started_ms.or(*started_at);
                    turn.opener.push(item);
                }
            }
            _ => {
                if let Some(turn) = turns.last_mut() {
                    turn.items.push(item);
                }
            }
        }
    }
    turns
}

/// Where a canvas is shown, or `None` while its arguments have not said.
/// Inline is honoured for a react canvas only (`artifact-placement.ts`).
fn placement(call: &Call) -> Option<Placement> {
    let placement = argument(&call.args, "artifactPlacement");
    let kind = argument(&call.args, "artifactKind").or_else(|| argument(&call.args, "kind"));
    let body_started = [
        "\"content\"",
        "\"artifactContent\"",
        "\"patches\"",
        "\"baseVersionTag\"",
    ]
    .iter()
    .any(|key| call.args.contains(key));
    match (placement.as_deref(), kind.as_deref()) {
        (Some("inline"), Some("react")) => Some(Placement::Inline),
        (Some("inline"), None) if call.result.is_none() && !body_started => None,
        (Some(_), _) => Some(Placement::Dock),
        (None, Some(kind)) if kind != "react" => Some(Placement::Dock),
        // The body has started, or the call is over, with no placement named.
        _ if call.result.is_some() || body_started => Some(Placement::Dock),
        _ => None,
    }
}

fn call(item: &Item) -> Option<Call> {
    let Item::Tool {
        id,
        name,
        summary,
        status,
        call,
    } = item
    else {
        return None;
    };
    Some(Call {
        id: id.clone(),
        tool: call.tool.clone(),
        label: name.clone(),
        summary: summary.clone(),
        args: call.args.clone(),
        args_complete: call.args_complete,
        output: call.output.clone(),
        result: call.result.clone(),
        error: call.error.clone(),
        failed: *status == ToolStatus::Failed,
        running: *status == ToolStatus::Running,
        started_ms: call.started_ms,
        ended_ms: call.ended_ms,
    })
}

fn event_id(event: &Event) -> &str {
    match event {
        Event::Content { id, .. }
        | Event::Thinking { id, .. }
        | Event::Chapter { id, .. }
        | Event::Note { id, .. } => id,
        Event::Tool(call) | Event::Canvas(call, _) => &call.id,
    }
}

/// A turn's events, the ids its requests count, and those requests.
fn events(turn: &Turn<'_>) -> (Vec<Event>, Vec<String>, Vec<Request>) {
    let mut events = Vec::new();
    let mut ids = Vec::new();
    let mut requests = Vec::new();
    for item in &turn.items {
        let event = match item {
            Item::Assistant { id, markdown } => Event::Content {
                id: id.clone(),
                text: markdown.clone(),
            },
            Item::Thinking {
                id,
                text,
                started_at,
                duration_ms,
            } => Event::Thinking {
                id: id.clone(),
                text: text.clone(),
                started_ms: *started_at,
                duration_ms: duration_ms.map(|d| d as i64),
            },
            Item::Tool { .. } => {
                let Some(call) = call(item) else { continue };
                match call.tool.as_str() {
                    // A rejected chapter stays a step, so its failure is seen.
                    "chapter" if !call.failed => match argument(&call.args, "title") {
                        Some(title) => Event::Chapter { id: call.id, title },
                        None => continue,
                    },
                    "present_artifact" => {
                        let side = placement(&call);
                        Event::Canvas(call, side)
                    }
                    _ => Event::Tool(call),
                }
            }
            Item::Event {
                id,
                kind,
                title,
                text,
            } => Event::Note {
                id: id.clone(),
                kind: match kind {
                    EventKind::BackgroundEnded => NoteKind::BackgroundEnded,
                    EventKind::AgentReport => NoteKind::AgentReport,
                    EventKind::Compaction => NoteKind::Compaction,
                    EventKind::Notice => NoteKind::Notice,
                },
                title: title.clone(),
                text: text.clone(),
            },
            // A message typed while the turn ran: drawn, but not counted.
            Item::User { id, text, .. } => {
                events.push(Event::Note {
                    id: id.clone(),
                    kind: NoteKind::Said,
                    title: "You".into(),
                    text: text.as_str().into(),
                });
                continue;
            }
            Item::Request {
                events: before,
                output_tokens,
                ms,
                estimated,
                ..
            } => {
                requests.push(Request {
                    events: *before as usize,
                    output_tokens: *output_tokens,
                    ms: ms.unwrap_or(0),
                    estimated: *estimated,
                });
                continue;
            }
        };
        ids.push(event_id(&event).to_string());
        events.push(event);
    }
    (events, ids, requests)
}

/// Where the answer starts is after this row: the turn's last thought, run or
/// chapter before anything that is itself the reply (`lastWorkRowIndex`).
fn last_work(rows: &[Row]) -> Option<usize> {
    let mut last = None;
    for (at, row) in rows.iter().enumerate() {
        match row {
            Row::Canvas { .. } => break,
            Row::Tools { calls, .. } if calls.iter().any(|c| c.tool == "plan_write") => break,
            Row::Thinking { .. } | Row::Tools { .. } | Row::Chapter { .. } => last = Some(at),
            _ => {}
        }
    }
    last
}

/// One turn's rows without work cards (`buildSections`): rows as they are,
/// and each chapter with the work under it as one entry.
fn uncarded(rows: &[Row], live: bool, out: &mut Vec<Entry>) {
    let chapter = |row: &Row| matches!(row, Row::Chapter { .. });
    let Some(newest) = rows.iter().rev().find_map(|row| match row {
        Row::Chapter { id, .. } => Some(id.clone()),
        _ => None,
    }) else {
        out.extend(rows.iter().cloned().map(Entry::Row));
        return;
    };
    let answer = last_work(rows).map_or(0, |at| at + 1);
    let mut at = 0;
    while at < rows.len() {
        let Row::Chapter { id, title } = &rows[at] else {
            out.push(Entry::Row(rows[at].clone()));
            at += 1;
            continue;
        };
        let end = rows[at + 1..]
            .iter()
            .position(chapter)
            .map_or(rows.len(), |n| at + 1 + n);
        let inside = end.min(answer.max(at + 1));
        out.push(Entry::Section {
            id: id.clone(),
            title: title.clone(),
            rows: rows[at + 1..inside].to_vec(),
            newest: *id == newest,
            live: live && end == rows.len(),
            era: newest.clone(),
        });
        out.extend(rows[inside..end].iter().cloned().map(Entry::Row));
        at = end;
    }
}

/// The whole chat as entries. `running`: the last turn is still going.
/// `cards`: a turn's work is folded into work cards.
pub fn entries(items: &[Item], running: bool, cards: bool) -> Vec<Entry> {
    let turns = turns(items);
    let last = turns.len() - 1;
    let mut out = Vec::new();
    for (number, turn) in turns.iter().enumerate() {
        for item in &turn.opener {
            if let Item::User {
                id,
                text,
                pictures,
                started_at,
                ended_at,
            } = item
            {
                out.push(Entry::User {
                    pictures: pictures.clone(),
                    id: id.clone(),
                    text: text.clone(),
                    started_ms: *started_at,
                    ended_ms: *ended_at,
                });
            }
        }
        let (events, ids, requests) = events(turn);
        let rows = build_rows(events);
        let live = running && number == last;
        if !cards {
            uncarded(&rows, live, &mut out);
            continue;
        }
        let parts = split_turn(&rows);
        let mut speeds = card_speeds(&rows, &parts, &ids, &requests).into_iter();
        for part in parts {
            out.push(match part {
                Part::Row(at) => Entry::Row(rows[at].clone()),
                Part::Card {
                    work,
                    mut tally,
                    closed,
                } => {
                    let work: Vec<Row> = work.iter().map(|&at| rows[at].clone()).collect();
                    // A running card's clock starts with the turn when its first
                    // step does not say when it began. Read back from disk no
                    // step does, and the one now running is not the first: its
                    // time would start the clock again at every look.
                    let began = match work.first() {
                        Some(Row::Thinking { started_ms, .. }) => *started_ms,
                        Some(Row::Tools { calls, .. }) => calls.first().and_then(|c| c.started_ms),
                        _ => None,
                    };
                    if live && began.is_none() {
                        tally.started_ms = turn.started_ms.or(tally.started_ms);
                    }
                    Entry::Card {
                        key: work.first().map(|r| r.id().to_string()).unwrap_or_default(),
                        work,
                        tally,
                        running: live && !closed,
                        speed: speeds.next().flatten(),
                    }
                }
            });
        }
    }
    out
}

#[cfg(test)]
#[path = "entries_tests.rs"]
mod tests;
