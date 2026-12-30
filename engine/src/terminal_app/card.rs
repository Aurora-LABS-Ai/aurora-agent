//! The work card: what Aurora did in a turn, between the user's message and
//! the answer. It works as the desktop app's work card does.
//!
//! - **While the turn runs the card is a fixed area that stays on screen.**
//!   Its title ("Working · 2m 54s · 31 steps", with the spinner) is always
//!   visible, and its steps scroll inside it: the newest at the bottom, the
//!   older ones leaving by its top, the wheel over it scrolls it. In Alvan's
//!   recording (2026-12-11, 2:02) the card had grown past the screen, the
//!   title and its spinner were gone off the top, and with the model writing
//!   a long file nothing on screen moved: "there is no way to tell whether he
//!   is working or stuck".
//! - **It can be put away and opened.** A click on the title folds it to the
//!   title alone; when the turn ends it folds by itself, and a click opens
//!   all of it.
//! - **One row per step, on the card's spine.** Reads, searches and the rest
//!   each keep their own row: folding several into one "Explored" line was
//!   tried and thrown out the same day ("you removed the work card's spine").
//! - A row's name follows where the step stands ("Search" waiting,
//!   "Searching", "Searched"). A command that worked says nothing about it;
//!   one that failed says "failed · exit 1" in red. A thought too short to
//!   have a clock gets no row. Aurora's words between steps are written as
//!   clearly as its answer. A chapter is a heading on the spine.

use unicode_width::UnicodeWidthStr;

use super::chat::{clock, detail_rows, spinner, wrap, Line, ADD_BG, DEL_BG, OPEN_LINES, OUTCOME_BAD, OUTCOME_GOOD};
use super::paint::fit;
use super::target::Target;
use super::theme::Theme;
use super::transcript::{Outcome, Step, Turn, TurnState, CHAPTER, NOTE, YOU};

/// The column a step's name is written in, before its label.
const KIND_COLUMN: usize = 9;
/// A running command names its background key once it has run this many
/// seconds: a quick one is over before the words could be read.
const BACKGROUND_HINT_AFTER: u64 = 3;
/// The fewest lines of steps a running card shows, however small the screen.
pub const FEWEST_LINES: usize = 3;

/// The fixed area of a running card: how many lines of steps fit under its
/// title, and how far the reader has scrolled up inside it (0 follows the
/// newest step).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub lines: usize,
    pub scroll: usize,
}

/// Which steps get a row: not the ones under a folded chapter, and not a
/// thought that passed in under a second.
fn rows(turn: &Turn) -> Vec<usize> {
    let mut under_folded = false;
    turn.steps
        .iter()
        .enumerate()
        .filter(|(_, step)| {
            if step.kind == CHAPTER {
                under_folded = step.folded;
                return true;
            }
            !under_folded && !step.is_passing_thought()
        })
        .map(|(i, _)| i)
        .collect()
}

/// Draw `turn`'s card onto `out`. With a `window` (the running turn's) the
/// steps are held to its lines; without one, all of them are drawn. Returns
/// how far the reader can scroll up inside the window.
pub(super) fn card(out: &mut Vec<Line>, t: &Theme, turn: &Turn, n: usize, width: usize, ms: Option<u128>, window: Option<Window>) -> usize {
    let steps = turn.steps.iter().filter(|s| s.is_work()).count();
    // A turn with nothing to open (a plain answer from a saved chat, with no
    // time kept) has no card: a title that says nothing is noise.
    if steps == 0 && turn.steps.is_empty() && turn.state == TurnState::Done && turn.elapsed().is_none() {
        return 0;
    }
    let count = format!("{steps} step{}", if steps == 1 { "" } else { "s" });
    // "Worked 1m 52s · 4 steps", or only the steps when the time was not kept.
    let facts = |lead: &str| match turn.elapsed() {
        Some(took) => format!(" {lead}{} · {count}", clock(took)),
        None => format!(" · {count}"),
    };
    let caret = if turn.folded { "▸ " } else { "▾ " };
    let title = match &turn.state {
        TurnState::Running => Line::new()
            .push(format!("  {} ", spinner(ms)), t.accent)
            .push("Working", t.ink)
            .push(format!(" · {} · {count}", clock(turn.elapsed().unwrap_or_default())), t.faint)
            .push(if turn.folded { "  ▸" } else { "" }, t.faint),
        TurnState::Done => Line::new().push(format!("  {caret}"), t.faint).push("Worked", t.dim).push(facts(""), t.faint),
        TurnState::Stopped => Line::new().push(format!("  {caret}"), t.faint).push("Stopped", t.dim).push(facts("after "), t.faint),
        TurnState::Failed(_) => Line::new().push(format!("  {caret}"), t.faint).push("Failed", OUTCOME_BAD).push(facts("after "), t.faint),
    };
    // The title folds the card, while it runs too: a card that could only
    // grow was the one thing on screen the user could not put away.
    out.push(title.hit(Target::Card(n)).in_card());
    if turn.folded {
        return 0;
    }
    let shown = rows(turn);
    let Some(last) = shown.last().copied() else { return 0 };
    let mut body: Vec<Line> = Vec::new();
    for i in shown {
        let spine = Spine { rail: if i == last { "  ╰─ " } else { "  ├─ " }, gutter: if i == last { "     " } else { "  │  " } };
        let step = &turn.steps[i];
        if step.kind == CHAPTER {
            chapter_heading(&mut body, t, turn, n, i, &spine, width);
        } else if step.kind == NOTE || step.kind == YOU {
            // What Aurora is telling you, so it is written as clearly as its
            // answer and never greyed like a thought (Alvan, 2026-12-10). A
            // message of yours that went into the turn is marked as yours.
            let lead = if step.kind == YOU { "You: " } else { "" };
            for (k, text) in wrap(&format!("{lead}{}", step.label), width.saturating_sub(8)).into_iter().enumerate() {
                body.push(Line::new().push(if k == 0 { spine.rail } else { spine.gutter }, t.lines).push(text, t.ink));
            }
        } else {
            step_row(&mut body, t, turn, n, i, &spine, width, ms);
        }
    }
    let Some(window) = window.filter(|window| body.len() > window.lines.max(FEWEST_LINES)) else {
        out.extend(body.into_iter().map(Line::in_card));
        return 0;
    };
    // The fixed area: `lines` of the steps, the newest at the bottom unless
    // the reader scrolled up inside it. What is out of sight is counted on
    // the area's first and last line, so nothing leaves without a trace.
    let lines = window.lines.max(FEWEST_LINES);
    let max_scroll = body.len() - lines;
    let scroll = window.scroll.min(max_scroll);
    let start = max_scroll - scroll;
    let counted = |n: usize, what: &str| format!("{n} {what} line{}", if n == 1 { "" } else { "s" });
    let mut area: Vec<Line> = body.into_iter().skip(start).take(lines).collect();
    if start > 0 {
        // The line it replaces is out of sight too.
        area[0] = Line::new().push("  │  ", t.lines).push(format!("↑ {} · scroll here to see them", counted(start + 1, "earlier")), t.faint);
    }
    if scroll > 0 {
        let end = area.len() - 1;
        area[end] = Line::new().push("  ╰─ ", t.lines).push(format!("↓ {}", counted(scroll + 1, "newer")), t.faint);
    }
    out.extend(area.into_iter().map(Line::in_card));
    max_scroll
}

/// How a row hangs on the card's spine: its first line, and the lines under
/// it.
struct Spine {
    rail: &'static str,
    gutter: &'static str,
}

/// A chapter: the agent's name for the part of the work that follows, as a
/// heading over its rows. The app's form (`ChapterHeading.tsx`): the title,
/// how long that part took, and a rule to the edge. It is a different kind
/// of line from a step and from the agent's words, so the card can be read
/// down its headings. A click folds the rows under it, up to the next one.
fn chapter_heading(out: &mut Vec<Line>, t: &Theme, turn: &Turn, n: usize, i: usize, spine: &Spine, width: usize) {
    let step = &turn.steps[i];
    // Room above, except under the card's own title.
    if !out.is_empty() {
        out.push(Line::new().push("  │", t.lines));
    }
    let under = turn.steps[i + 1..].iter().take_while(|s| s.kind != CHAPTER).filter(|s| s.is_work()).count();
    // How long the part took: known once the next chapter starts or the turn
    // ends, counting while it is the open one, absent in a saved chat.
    let took = step.took.or_else(|| (turn.state == TurnState::Running).then(|| step.started.elapsed()));
    let mut facts = took.filter(|took| took.as_secs() >= 1).map(clock).unwrap_or_default();
    if step.folded {
        let count = format!("{under} step{}", if under == 1 { "" } else { "s" });
        facts = if facts.is_empty() { count } else { format!("{facts} · {count}") };
    }
    let caret = if step.folded { "▸ " } else { "▾ " };
    let title = fit(&step.label, width.saturating_sub(5 + 2 + facts.width() + 6));
    let used = 5 + 2 + title.width() + if facts.is_empty() { 0 } else { facts.width() + 2 } + 1;
    let mut line = Line::new().push(spine.rail, t.lines).push(caret, t.faint).bold(title, t.accent);
    if !facts.is_empty() {
        line = line.push(format!("  {facts}"), t.faint);
    }
    line = line.push(format!(" {}", "─".repeat(width.saturating_sub(used + 1))), t.lines);
    out.push(line.hit(Target::Step(n, i)));
}

/// A step's name on its row, by where it stands: "Search" while it waits,
/// "Searching" while it runs, "Searched" once it is done.
fn kind_word(step: &Step) -> &str {
    const WORDS: [(&str, &str, &str); 10] = [
        ("Run", "Running", "Ran"),
        ("Edit", "Editing", "Edited"),
        ("Write", "Writing", "Wrote"),
        ("Read", "Reading", "Read"),
        ("Search", "Searching", "Searched"),
        ("Find", "Finding", "Found"),
        ("List", "Listing", "Listed"),
        ("Move", "Moving", "Moved"),
        ("Delete", "Deleting", "Deleted"),
        ("Thought", "Thinking", "Thought"),
    ];
    let Some((_, running, done)) = WORDS.iter().find(|(base, _, _)| *base == step.kind) else { return &step.kind };
    match step.outcome {
        Outcome::Running if step.begun || step.kind == "Thought" => running,
        Outcome::Running => &step.kind,
        _ => done,
    }
}

/// One step's row, and under it what it holds while it is open.
#[allow(clippy::too_many_arguments)]
fn step_row(out: &mut Vec<Line>, t: &Theme, turn: &Turn, n: usize, i: usize, spine: &Spine, width: usize, ms: Option<u128>) {
    let step = &turn.steps[i];
    let room = width.saturating_sub(5 + 2 + KIND_COLUMN + 1 + 22);
    // A name as long as the column still gets a space before its label.
    let name = |word: &str| if word.width() >= KIND_COLUMN { format!("{word} ") } else { format!("{word:<w$}", w = KIND_COLUMN) };
    let line = Line::new().push(spine.rail, t.lines);
    // Asked for and not started yet (the model is still writing its other
    // calls, or a step in front is still running): no spinner and no clock
    // of its own, and "waiting" when it is behind a running one.
    if step.outcome == Outcome::Running && !step.begun && step.kind != "Thought" {
        let line = line.push("· ", t.faint).push(name(kind_word(step)), t.faint).push(fit(&step.label, room), t.faint);
        out.push(if turn.waits(i) { line.push("  waiting", t.faint) } else { line });
        return;
    }
    let mut line = match step.outcome {
        Outcome::Running => line.push(format!("{} ", spinner(ms)), t.accent),
        _ if step.has_detail() => line.push(if step.open { "▾ " } else { "› " }, t.faint),
        _ => line.push("  ", t.faint),
    };
    line = line.push(name(kind_word(step)), t.dim).push(fit(&step.label, room), t.ink);
    // What came back, in a few words ("184 lines"). A command's is how it
    // failed, and goes with its outcome below.
    if let Some(fact) = step.fact.as_ref().filter(|_| step.kind != "Run") {
        line = line.push(format!("  {fact}"), t.faint);
    }
    if let Some((added, removed)) = step.change {
        line = line.push("  ", t.ink).push(format!("+{added}"), OUTCOME_GOOD).push(" ", t.ink).push(format!("−{removed}"), OUTCOME_BAD);
    }
    // A clock only where there is a time worth reading: a step read back
    // from a saved chat has none, and one that took under a second would
    // only say "0s" down the whole card.
    let took = match step.outcome {
        Outcome::Running => Some(step.started.elapsed()),
        _ => step.took,
    }
    .filter(|took| took.as_secs() >= 1);
    let timed = |line: Line| match took {
        Some(took) => line.push(format!("  {}", clock(took)), t.faint),
        None => line,
    };
    // A command that is running can be sent to the background, by its key
    // or by a click on its row.
    let to_background = step.kind == "Run" && step.outcome == Outcome::Running && !step.has_detail();
    line = match step.outcome {
        Outcome::Running => {
            let line = timed(line);
            if to_background && took.is_some_and(|took| took.as_secs() >= BACKGROUND_HINT_AFTER) {
                line.push("  ·  ", t.faint).push("Ctrl+B", t.dim).push(" background", t.faint)
            } else {
                line
            }
        }
        // The one outcome that is coloured: something went wrong.
        Outcome::Failed => {
            let line = match took {
                Some(_) => timed(line).push(" · ", t.faint),
                None => line.push("  ", t.faint),
            };
            match step.fact.as_ref().filter(|_| step.kind == "Run") {
                Some(how) => line.push(format!("failed · {how}"), OUTCOME_BAD),
                None => line.push("failed", OUTCOME_BAD),
            }
        }
        // A step that worked says nothing about it; only how long it took.
        Outcome::Done => timed(line),
    };
    let toggle = Target::Step(n, i);
    out.push(if step.has_detail() {
        line.hit(toggle)
    } else if to_background {
        line.hit(Target::Background)
    } else {
        line
    });
    if !step.open {
        return;
    }
    // Opened: every line of it closes it on a click, so the way out is
    // wherever the pointer already is. At most OPEN_LINES of it show: the
    // newest of a step still running, the first of a finished one.
    let lead = || Line::new().push(spine.gutter, t.lines).push("│ ", t.lines);
    let inner = width.saturating_sub(10);
    let (rows, cut_short) = detail_rows(&step.detail, inner.max(10));
    let hidden = rows.len().saturating_sub(OPEN_LINES);
    let newest = step.outcome == Outcome::Running;
    let shown = if hidden == 0 {
        &rows[..]
    } else if newest {
        &rows[hidden..]
    } else {
        &rows[..OPEN_LINES]
    };
    // The way to the whole of it: when rows are left out, and when a line of
    // code was cut at the edge.
    let more = (hidden > 0 || cut_short).then(|| {
        let count = match (hidden, newest) {
            (0, _) => String::new(),
            (1, true) => "… 1 earlier line · ".to_string(),
            (1, false) => "… 1 more line · ".to_string(),
            (many, true) => format!("… {many} earlier lines · "),
            (many, false) => format!("… {many} more lines · "),
        };
        lead().push(count, t.faint).push("show all", t.accent).hit(Target::ShowAll(n, i))
    });
    let mut more = more.into_iter();
    if newest {
        out.extend(more.by_ref());
    }
    for (mark, body) in shown {
        out.push(
            match *mark {
                '+' => lead().on(format!("+ {body:<w$}", w = inner.saturating_sub(2)), OUTCOME_GOOD, ADD_BG),
                '-' => lead().on(format!("- {body:<w$}", w = inner.saturating_sub(2)), OUTCOME_BAD, DEL_BG),
                _ => lead().push(body.as_str(), t.dim),
            }
            .hit(toggle),
        );
    }
    out.extend(more);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn text(line: &Line) -> String {
        line.parts.iter().map(|part| part.0.as_str()).collect::<String>().trim_end().to_string()
    }

    /// The card of `turn`, as the text of its lines, and how far its window
    /// can be scrolled.
    fn drawn(turn: &Turn, window: Option<Window>) -> (Vec<String>, usize) {
        let theme = &super::super::theme::built_in()[0];
        let mut out = Vec::new();
        let max = card(&mut out, theme, turn, 0, 100, None, window);
        (out.iter().map(text).collect(), max)
    }

    fn done(turn: &mut Turn, id: &str, name: &str, input: serde_json::Value, result: serde_json::Value) {
        turn.apply(&json!({"type":"tool_use","id":id,"name":name,"input":input}));
        turn.apply(&json!({"type":"tool_execution_result","id":id,"name":name,"input":{},"content":result.to_string(),"is_error":false}));
    }

    /// Alvan, 2026-12-11: "you removed the work card's spine, you added
    /// stupid explore". Every step is a row of its own on the spine; only a
    /// thought that passed in under a second has none.
    #[test]
    fn every_step_is_a_row_on_the_spine() {
        let mut t = Turn::new("t1", "count the playing accounts", 0);
        t.apply(&json!({"type":"thinking","text":"Where is it counted?"}));
        done(&mut t, "r1", "file_read", json!({"path":["knowledge.md","lesson.md"]}), json!({"files":[{"success":true,"lines":300},{"success":true,"lines":112}]}));
        done(&mut t, "o1", "code", json!({"op":"outline","path":"src/groups.ts"}), json!({"ok":true}));
        done(&mut t, "s1", "grep", json!({"pattern":"playback"}), json!({"matches":4}));
        t.apply(&json!({"type":"text_delta","delta":"Merge those two imports while I'm here."}));
        done(&mut t, "e1", "file_edit", json!({"path":"src/groups.ts","old_string":"a","new_string":"b\nc"}), json!({"ok":true}));
        assert_eq!(
            drawn(&t, None).0,
            [
                "  ⠋ Working · 0s · 5 steps",
                "  ├─ › Read     knowledge.md, lesson.md  412 lines",
                "  ├─ › Code     outline groups.ts",
                "  ├─ › Searched playback",
                "  ├─ Merge those two imports while I'm here.",
                "  ╰─ › Edited   groups.ts  +2 −1",
            ]
        );
    }

    fn a_long_running_turn(steps: usize) -> Turn {
        let mut t = Turn::new("t1", "do a lot", 0);
        for k in 1..=steps {
            done(&mut t, &format!("s{k}"), "grep", json!({"pattern": format!("pattern {k}")}), json!({"matches":1}));
        }
        t
    }

    /// Alvan's recording, 2026-12-11, 2:02: the running card had grown past
    /// the screen, so its title and spinner were off the top and nothing on
    /// screen moved. The running card is a fixed area: the title, then as
    /// many lines of steps as it is given, the newest at the bottom.
    #[test]
    fn a_running_card_stays_in_its_area_with_the_newest_step_at_the_bottom() {
        let t = a_long_running_turn(30);
        let (lines, max) = drawn(&t, Some(Window { lines: 6, scroll: 0 }));
        assert_eq!(lines.len(), 1 + 6, "the title and six lines, however many steps there are");
        assert!(lines[0].contains("Working") && lines[0].contains("30 steps"));
        assert_eq!(lines[1], "  │  ↑ 25 earlier lines · scroll here to see them");
        assert_eq!(lines[6], "  ╰─ › Searched pattern 30", "the newest step is on the bottom line");
        assert_eq!(max, 24);

        // Scrolled up inside it: older steps, and a count of the newer ones.
        let (lines, _) = drawn(&t, Some(Window { lines: 6, scroll: 24 }));
        assert_eq!(lines[1], "  ├─ › Searched pattern 1", "the first step: nothing is above it");
        assert_eq!(lines[6], "  ╰─ ↓ 25 newer lines");
        // Past the top is the top.
        assert_eq!(drawn(&t, Some(Window { lines: 6, scroll: 999 })).0, lines);
    }

    #[test]
    fn a_card_that_fits_its_area_is_drawn_whole_and_a_finished_one_has_no_area() {
        let t = a_long_running_turn(3);
        let (lines, max) = drawn(&t, Some(Window { lines: 6, scroll: 0 }));
        assert_eq!((lines.len(), max), (4, 0));
        let mut finished = a_long_running_turn(30);
        finished.end(TurnState::Done);
        assert_eq!(drawn(&finished, None).0.len(), 31, "opened after the turn, all of it is there");
        finished.folded = true;
        assert_eq!(drawn(&finished, None).0, ["  ▸ Worked 0s · 30 steps"]);
    }

    /// Alvan, 2026-12-10: "passed" after every `git log` and `cat` was
    /// "bullshit". A command that worked says nothing; one that failed says
    /// how, and that is the only colour on the row.
    #[test]
    fn a_command_says_nothing_when_it_worked_and_how_it_failed_when_it_did_not() {
        let mut t = Turn::new("t1", "run them", 0);
        done(&mut t, "a", "shell_execute", json!({"command":"git log -8 --oneline"}), json!({"success":true,"stdout":"abc","stderr":"","exitCode":0}));
        done(&mut t, "b", "shell_execute", json!({"command":"pnpm test"}), json!({"success":false,"stdout":"","stderr":"2 failed","exitCode":1}));
        t.steps[1].took = Some(std::time::Duration::from_secs(19));
        let (lines, _) = drawn(&t, None);
        assert_eq!(&lines[1..], ["  ├─ › Ran      git log -8 --oneline", "  ╰─ › Ran      pnpm test  19s · failed · exit 1"]);
        let theme = &super::super::theme::built_in()[0];
        let mut out = Vec::new();
        card(&mut out, theme, &t, 0, 100, None, None);
        assert!(!out[1].parts.iter().any(|part| part.1 == OUTCOME_GOOD), "no green on a command that worked");
        assert!(out[2].parts.iter().any(|part| part.1 == OUTCOME_BAD && part.0 == "failed · exit 1"));
    }

    #[test]
    fn a_steps_name_follows_where_it_stands() {
        let mut t = Turn::new("t1", "go", 0);
        t.apply(&json!({"type":"tool_use","id":"run","name":"shell_execute","input":{"command":"pnpm test"}}));
        t.apply(&json!({"type":"tool_use","id":"s","name":"grep","input":{"pattern":"Chip"}}));
        t.apply(&json!({"type":"tool_execution_start","id":"run","name":"shell_execute","input":{}}));
        assert_eq!(&drawn(&t, None).0[1..], ["  ├─ ⠋ Running  pnpm test", "  ╰─ · Search   Chip  waiting"]);
    }
}
