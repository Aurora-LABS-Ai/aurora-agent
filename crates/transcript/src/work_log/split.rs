//! Which rows of a turn are work, and which are the answer: `split-turn.ts`,
//! kept rule for rule. Pure.
//!
//! Text the model wrote and then kept working after is narration and goes into
//! the card. Text after the last step sits below it. A question, a report of
//! [`LONG_TEXT`] characters or more that work follows, and an inline canvas end
//! the card; later work starts a new one. The rule reads only the order of the
//! rows, so a row's side is fixed once decided and a reopened chat splits as the
//! live turn did.

#[cfg(test)]
use std::collections::HashSet;

use super::model::{NoteKind, Placement, Row};

/// Counted as JavaScript counts a string's length, so both windows agree.
pub const LONG_TEXT: usize = 600;

/// Counts and clock for the card's header.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    pub thoughts: u32,
    pub calls: u32,
    pub reads: u32,
    pub commands: u32,
    /// Earliest and latest known time of any step (epoch ms).
    pub started_ms: Option<i64>,
    pub ended_ms: Option<i64>,
    /// The first call's id: what the open state is kept under.
    pub first_call: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Card {
        /// Positions in the turn's rows.
        work: Vec<usize>,
        tally: Tally,
        /// A question or a report ended it: it takes no more rows.
        closed: bool,
    },
    Row(usize),
}

/// A thought, a tool run or a chapter.
pub fn is_work(row: &Row) -> bool {
    matches!(
        row,
        Row::Thinking { .. } | Row::Tools { .. } | Row::Chapter { .. }
    )
}

/// Rows that open a turn someone other than the person started.
fn is_opener(row: &Row) -> bool {
    matches!(
        row,
        Row::Note {
            kind: NoteKind::AgentReport | NoteKind::BackgroundEnded,
            ..
        }
    )
}

fn is_question(row: &Row) -> bool {
    matches!(row, Row::Tools { calls, .. } if calls.first().is_some_and(|c| c.tool == "ask_question"))
}

pub(crate) fn is_long_text(row: &Row) -> bool {
    // A reply with a layout block is part of the answer however short it is.
    matches!(row, Row::Content { text, .. }
        if text.encode_utf16().count() >= LONG_TEXT || has_layout(text))
}

fn has_layout(text: &str) -> bool {
    text.lines().any(|line| {
        line.trim_start()
            .strip_prefix("```")
            .and_then(|info| info.split_whitespace().next())
            .is_some_and(aurora_reply_layout::handles)
    })
}

pub fn tally(rows: &[Row], work: &[usize]) -> Tally {
    let mut t = Tally::default();
    fn seen(t: &mut Tally, start: Option<i64>, end: Option<i64>) {
        if let Some(start) = start {
            t.started_ms = Some(t.started_ms.map_or(start, |s| s.min(start)));
            t.ended_ms = Some(t.ended_ms.map_or(start, |e| e.max(start)));
        }
        if let Some(end) = end {
            t.ended_ms = Some(t.ended_ms.map_or(end, |e| e.max(end)));
        }
    }
    for &at in work {
        match &rows[at] {
            Row::Thinking {
                started_ms,
                duration_ms,
                ..
            } => {
                t.thoughts += 1;
                seen(
                    &mut t,
                    *started_ms,
                    started_ms.zip(*duration_ms).map(|(s, d)| s + d),
                );
            }
            Row::Tools { calls, .. } => {
                for call in calls {
                    t.calls += 1;
                    t.first_call.get_or_insert_with(|| call.id.clone());
                    t.reads += u32::from(call.tool == "file_read");
                    t.commands +=
                        u32::from(call.tool == "shell_execute" || call.tool == "shell_spawn");
                    seen(&mut t, call.started_ms, call.ended_ms);
                }
            }
            Row::Canvas { call, .. } => {
                t.calls += 1;
                t.first_call.get_or_insert_with(|| call.id.clone());
                seen(&mut t, call.started_ms, call.ended_ms);
            }
            _ => {}
        }
    }
    t
}

struct Split<'a> {
    rows: &'a [Row],
    parts: Vec<Part>,
    /// The card taking rows, as a position in `parts`.
    card: Option<usize>,
    any_card: bool,
}

impl Split<'_> {
    fn loose(&mut self, items: &[usize]) {
        self.parts.extend(items.iter().map(|&at| Part::Row(at)));
    }

    fn into_card(&mut self, items: &[usize]) {
        let mut rest = items;
        if self.card.is_none() {
            // What opened the turn for someone else stays above its first card.
            if !self.any_card {
                let openers = rest
                    .iter()
                    .take_while(|&&at| is_opener(&self.rows[at]))
                    .count();
                self.loose(&rest[..openers]);
                rest = &rest[openers..];
            }
            if rest.is_empty() {
                return;
            }
            self.card = Some(self.parts.len());
            self.any_card = true;
            self.parts.push(Part::Card {
                work: Vec::new(),
                tally: Tally::default(),
                closed: false,
            });
        }
        if let Some(Part::Card { work, .. }) = self.card.map(|at| &mut self.parts[at]) {
            work.extend_from_slice(rest);
        }
    }

    fn end_card(&mut self) {
        if let Some(Part::Card { closed, .. }) = self.card.take().map(|at| &mut self.parts[at]) {
            *closed = true;
        }
    }
}

pub fn split_turn(rows: &[Row]) -> Vec<Part> {
    let mut s = Split {
        rows,
        parts: Vec::new(),
        card: None,
        any_card: false,
    };
    // Rows since the last step: drawn below the card until the next step
    // decides their side.
    let mut pending: Vec<usize> = Vec::new();

    for (at, row) in rows.iter().enumerate() {
        // A canvas is part of the answer when inline, a step when docked, and
        // waits below the card while its placement is unknown.
        let side = match row {
            Row::Canvas { side, .. } => {
                side.or((at + 1 < rows.len()).then_some(Placement::Dock))
            }
            _ => None,
        };
        if side == Some(Placement::Inline) || (side.is_none() && is_question(row)) {
            s.loose(&pending);
            pending.clear();
            s.end_card();
            s.loose(&[at]);
            continue;
        }
        if side.is_none() && !is_work(row) {
            pending.push(at);
            continue;
        }
        match pending.iter().position(|&w| is_long_text(&rows[w])) {
            Some(report) => {
                s.into_card(&pending[..report]);
                s.loose(&pending[report..]);
                s.end_card();
            }
            None => s.into_card(&pending),
        }
        pending.clear();
        s.into_card(&[at]);
    }
    s.loose(&pending);

    for part in &mut s.parts {
        if let Part::Card { work, tally: t, .. } = part {
            *t = tally(rows, work);
        }
    }
    s.parts
}

/// Positions in a card's `work` of rows that were drawn below the card last time
/// and are inside it now: they moved in, and are taken where they stood.
#[cfg(test)]
pub fn handed_over(before: &HashSet<String>, rows: &[Row], work: &[usize]) -> Vec<usize> {
    work.iter()
        .enumerate()
        .filter(|(_, &at)| !before.contains(rows[at].id()) && !is_work(&rows[at]))
        .map(|(position, _)| position)
        .collect()
}

#[cfg(test)]
#[path = "split_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "split_parity.rs"]
mod parity;
