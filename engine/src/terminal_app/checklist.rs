//! The agent's checklist, in the top-right corner of the chat.
//!
//! One line while closed ("✓ 2/5 · Run the terminal tests ▾"); a click opens
//! the whole list over the corner, and a click anywhere on it closes it
//! again (Alvan's pick A of card 02,
//! `Documents/aurora-terminal-interactive-designs.html`). The list is the
//! engine's own (`TaskCreate` / `TaskUpdate`, kept in the chat's
//! `todos.json`), the same one the desktop app's header shows.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

use super::chat::OUTCOME_GOOD;
use super::paint::{fill, fit, panel, put, style};
use super::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Todo,
    Now,
    Done,
    /// Dropped: kept in the list, struck from the count.
    Dropped,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checklist {
    pub items: Vec<(State, String)>,
    pub open: bool,
}

/// The open list is this wide.
const WIDTH: u16 = 46;

impl Checklist {
    /// From the engine's list (`TodoList::to_event_payload`): an array of
    /// `{content, activeForm, status}`.
    pub fn set(&mut self, todos: &Value) {
        self.items = todos
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let state = match item["status"].as_str()? {
                            "completed" => State::Done,
                            "in_progress" => State::Now,
                            "cancelled" => State::Dropped,
                            _ => State::Todo,
                        };
                        // What is being done reads as doing ("Running the
                        // tests"), when the agent gave that form.
                        let doing = item["activeForm"].as_str().filter(|t| state == State::Now && !t.trim().is_empty());
                        Some((state, doing.or(item["content"].as_str())?.trim().to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        if self.items.is_empty() {
            self.open = false;
        }
    }

    /// The corner's one line, or `None` with no list: how many are done, and
    /// the step in hand (else the next one).
    pub fn pill(&self) -> Option<String> {
        let counted: Vec<&(State, String)> = self.items.iter().filter(|(state, _)| *state != State::Dropped).collect();
        if counted.is_empty() {
            return None;
        }
        let done = counted.iter().filter(|(state, _)| *state == State::Done).count();
        let step = counted
            .iter()
            .find(|(state, _)| *state == State::Now)
            .or_else(|| counted.iter().find(|(state, _)| *state == State::Todo))
            .map(|(_, text)| text.as_str());
        let caret = if self.open { "▴" } else { "▾" };
        Some(match step {
            Some(step) => format!("✓ {done}/{} · {} {caret}", counted.len(), fit(step, 30)),
            None => format!("✓ {done}/{} · all done {caret}", counted.len()),
        })
    }
}

/// Where the corner's line goes on the chat's title row, and the open list
/// under it, kept inside `within` (the chat's own area: a long list never
/// reaches down over the message box). `None` when there is no list.
pub fn layout(list: &Checklist, title_row: Rect, within: Rect) -> Option<(Rect, Option<Rect>)> {
    let pill = list.pill()?;
    let width = (pill.width() as u16).min(title_row.width);
    let line = Rect::new(title_row.right().saturating_sub(width + 1), title_row.y, width, 1);
    let top = title_row.y + 1;
    let room = within.bottom().saturating_sub(top);
    // A title, a gap and at least one step, or it is not worth opening.
    let panel = (list.open && room >= 3).then(|| {
        let w = WIDTH.min(within.width.saturating_sub(2));
        let h = (list.items.len().min(u16::MAX as usize - 3) as u16 + 3).min(room);
        Rect::new(title_row.right().saturating_sub(w + 1), top, w, h)
    });
    Some((line, panel))
}

pub fn draw(buf: &mut Buffer, theme: &Theme, list: &Checklist, line: Rect, open: Option<Rect>, lit: bool) {
    let Some(pill) = list.pill() else { return };
    let bg = lit.then_some(theme.highlight);
    put(buf, line.x, line.y, &pill, line.width, style(theme, if lit { theme.highlight_ink } else { theme.dim }, bg));
    let Some(r) = open else { return };
    let back = Some(panel(theme));
    fill(buf, r, style(theme, theme.ink, back));
    let counted = list.items.iter().filter(|(state, _)| *state != State::Dropped).count();
    let done = list.items.iter().filter(|(state, _)| *state == State::Done).count();
    let used = put(buf, r.x + 1, r.y, "Checklist", r.width.saturating_sub(2), style(theme, theme.ink, back).add_modifier(Modifier::BOLD));
    put(buf, r.x + 3 + used, r.y, &format!("{done} of {counted}"), r.width.saturating_sub(used + 4), style(theme, theme.faint, back));
    // Rows that fit; the step in hand is kept in view when the list is long.
    let room = r.height.saturating_sub(3) as usize;
    let now = list.items.iter().position(|(state, _)| *state == State::Now).unwrap_or(0);
    let first = (now + 1).saturating_sub(room).min(list.items.len().saturating_sub(room));
    for (i, (state, text)) in list.items.iter().enumerate().skip(first).take(room) {
        let y = r.y + 2 + (i - first) as u16;
        let (mark, mark_ink, ink) = match state {
            State::Done => ("✓", OUTCOME_GOOD, theme.faint),
            State::Now => ("▸", theme.accent, theme.ink),
            State::Todo => ("○", theme.faint, theme.dim),
            State::Dropped => ("–", theme.faint, theme.faint),
        };
        put(buf, r.x + 1, y, mark, 1, style(theme, mark_ink, back));
        let mut text_style = style(theme, ink, back);
        if *state == State::Now {
            text_style = text_style.add_modifier(Modifier::BOLD);
        }
        if *state == State::Dropped {
            text_style = text_style.add_modifier(Modifier::CROSSED_OUT);
        }
        put(buf, r.x + 3, y, text, r.width.saturating_sub(4), text_style);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn list() -> Checklist {
        let mut list = Checklist::default();
        list.set(&json!([
            {"id":"1","content":"Make the patterns comparable","activeForm":"Making the patterns comparable","status":"completed"},
            {"id":"2","content":"Run the terminal tests","activeForm":"Running the terminal tests","status":"in_progress"},
            {"id":"3","content":"Run the app's tests","activeForm":"","status":"pending"},
            {"id":"4","content":"Port the old menu","activeForm":"","status":"cancelled"},
        ]));
        list
    }

    #[test]
    fn the_corner_says_how_far_and_what_is_in_hand() {
        let mut list = list();
        assert_eq!(list.pill().as_deref(), Some("✓ 1/3 · Running the terminal tests ▾"), "a dropped step is not counted");
        list.open = true;
        assert!(list.pill().unwrap().ends_with('▴'));
        list.items[1].0 = State::Done;
        assert_eq!(list.pill().as_deref(), Some("✓ 2/3 · Run the app's tests ▴"), "nothing in hand: the next step");
        list.items[2].0 = State::Done;
        assert_eq!(list.pill().as_deref(), Some("✓ 3/3 · all done ▴"));
    }

    #[test]
    fn no_list_means_no_corner_and_an_emptied_list_closes() {
        let mut list = list();
        list.open = true;
        list.set(&json!([]));
        assert_eq!((list.pill(), list.open), (None, false));
        assert_eq!(layout(&list, Rect::new(0, 0, 100, 1), Rect::new(0, 0, 100, 30)), None);
        list.set(&json!("not a list"));
        assert_eq!(list.pill(), None);
    }

    #[test]
    fn the_open_list_hangs_under_its_line_in_the_corner() {
        let mut list = list();
        let area = Rect::new(0, 0, 100, 30);
        let (line, open) = layout(&list, Rect::new(0, 0, 100, 1), area).unwrap();
        assert_eq!((line.right(), line.y, open), (99, 0, None));
        list.open = true;
        let (_, open) = layout(&list, Rect::new(0, 0, 100, 1), area).unwrap();
        let open = open.unwrap();
        assert_eq!((open.right(), open.y, open.height), (99, 1, 7), "a title, a gap, four steps, a gap");
    }
}
