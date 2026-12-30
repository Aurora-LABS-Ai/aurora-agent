//! The one window every choice opens in: models, chats, themes, settings.
//! Design: card 01 of `Documents/aurora-terminal-interactive-designs.html`.
//!
//! A title with "esc" in its corner, a search line, the rows in sections, and
//! one line of keys. Type to search, ↑ ↓ or the mouse to move, Enter or a
//! click to choose, Esc or a click beside it to close. One highlight for the
//! mouse and the keyboard.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use unicode_width::UnicodeWidthStr;

use super::paint::{fill, fit_end, panel, put, style};
use super::theme::Theme;

/// What the window is for, so the app knows what choosing a row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Chats,
    Models,
    Themes,
    Settings,
    /// The commands, for when the message box is in use and typing `/`
    /// would land in the middle of a message.
    Commands,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    /// What choosing it acts on: a chat's id, a model's `provider:key`, or a
    /// page of this window to go to (`page:<name>`).
    pub id: String,
    pub title: String,
    /// The quiet words on the right: when a chat was last used, a model's
    /// size and provider, whether a switch is on.
    pub detail: String,
    /// The chat or model in use now, marked with a dot.
    pub current: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Section {
    pub head: Option<String>,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picker {
    pub kind: Kind,
    /// Which page of a window with several is showing (the model list's
    /// "most used", "all providers", one provider). Empty for the others.
    pub page: String,
    title: String,
    keys: String,
    /// `None` while the rows are being read.
    sections: Option<Vec<Section>>,
    /// What a search looks through when it is more than the rows on this
    /// page: every model, whichever provider's page is open.
    everything: Vec<Row>,
    /// Said in place of the rows when reading them failed.
    problem: Option<String>,
    filter: String,
    /// The lit row, counted in the rows shown.
    at: usize,
    /// The first line of the body on screen.
    top: usize,
}

/// The window is at most this wide and shows at most this many body lines.
const WIDTH: u16 = 68;
const MAX_BODY: u16 = 18;

/// One line of the body, as drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BodyLine {
    Blank,
    Head(usize),
    /// A row: its index among the rows shown.
    Row(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerLayout {
    pub frame: Rect,
    /// The "esc" in the corner, for a click.
    pub close: Rect,
    filter: Rect,
    /// Where the rows are: what a drag selects in.
    pub body: Rect,
    /// The rows on screen and which row each is.
    pub rows: Vec<(Rect, usize)>,
    keys: Rect,
}

impl Picker {
    pub fn new(kind: Kind, title: &str, keys: &str) -> Self {
        Self {
            kind,
            page: String::new(),
            title: title.to_string(),
            keys: keys.to_string(),
            sections: None,
            everything: Vec::new(),
            problem: None,
            filter: String::new(),
            at: 0,
            top: 0,
        }
    }

    /// The rows of this page. The lit row starts on the current one. What
    /// was typed while the rows were still being read stays typed and is
    /// applied to them.
    pub fn show(&mut self, sections: Vec<Section>) {
        self.sections = Some(sections);
        self.problem = None;
        self.top = 0;
        self.at = if self.filter.trim().is_empty() { self.shown().iter().position(|row| row.current).unwrap_or(0) } else { 0 };
    }

    /// The same rows with new words in them (a switch flipped): the lit row
    /// and the search stay where they are.
    pub fn refresh(&mut self, sections: Vec<Section>) {
        self.sections = Some(sections);
    }

    /// Everything a search should look through, when that is more than the
    /// page's own rows.
    pub fn search_through(&mut self, rows: Vec<Row>) {
        self.everything = rows;
    }

    pub fn fail(&mut self, problem: String) {
        self.sections = Some(Vec::new());
        self.problem = Some(problem);
    }

    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// Whether `row` holds every word typed, in any order (the window's
    /// search rule in the app).
    fn matches(&self, row: &Row) -> bool {
        let hay = format!("{} {}", row.title, row.detail).to_lowercase();
        self.filter.split_whitespace().all(|word| hay.contains(&word.to_lowercase()))
    }

    /// The sections as shown: the page as it is, or with a search typed, the
    /// matching rows with no headings.
    fn sections_shown(&self) -> Vec<Section> {
        let Some(sections) = &self.sections else { return Vec::new() };
        if self.filter.trim().is_empty() {
            return sections.clone();
        }
        let pool: Vec<&Row> =
            if self.everything.is_empty() { sections.iter().flat_map(|s| &s.rows).collect() } else { self.everything.iter().collect() };
        // A row that only moves between pages is not something to find.
        let rows = pool.into_iter().filter(|row| !row.id.starts_with("page:") && self.matches(row)).cloned().collect();
        vec![Section { head: None, rows }]
    }

    fn shown(&self) -> Vec<Row> {
        self.sections_shown().into_iter().flat_map(|s| s.rows).collect()
    }

    pub fn chosen(&self) -> Option<Row> {
        self.shown().into_iter().nth(self.at)
    }

    pub fn type_text(&mut self, text: &str) {
        self.filter.extend(text.chars().filter(|c| !c.is_control()));
        (self.at, self.top) = (0, 0);
    }

    pub fn backspace(&mut self) {
        self.filter.pop();
        (self.at, self.top) = (0, 0);
    }

    /// Move the lit row by `by` rows, stopping at the ends.
    pub fn step(&mut self, by: isize) {
        let count = self.shown().len();
        if count > 0 {
            self.at = self.at.saturating_add_signed(by).min(count - 1);
        }
    }

    /// Light a row (the mouse is on it).
    pub fn light(&mut self, row: usize) {
        if row < self.shown().len() {
            self.at = row;
        }
    }

    /// What the body says when there are no rows to draw.
    fn empty_line(&self) -> Option<String> {
        if let Some(problem) = &self.problem {
            return Some(problem.clone());
        }
        self.sections.as_ref()?;
        if !self.shown().is_empty() {
            return None;
        }
        Some(if self.filter.trim().is_empty() {
            match self.kind {
                Kind::Chats => "No chats in this project yet. Send a message to start one.".to_string(),
                _ => "Nothing to choose here.".to_string(),
            }
        } else {
            format!("Nothing matches “{}”.", self.filter)
        })
    }

    /// The body, line by line: a heading over each section, a gap between
    /// sections.
    fn body_lines(&self) -> Vec<BodyLine> {
        let mut lines = Vec::new();
        let mut row = 0;
        for (n, section) in self.sections_shown().iter().enumerate() {
            if section.rows.is_empty() {
                continue;
            }
            if !lines.is_empty() {
                lines.push(BodyLine::Blank);
            }
            if section.head.is_some() {
                lines.push(BodyLine::Head(n));
            }
            for _ in &section.rows {
                lines.push(BodyLine::Row(row));
                row += 1;
            }
        }
        lines
    }
}

/// Where the window goes on a screen of `area`. Also scrolls the body so the
/// lit row is on screen.
pub fn layout(area: Rect, picker: &mut Picker) -> PickerLayout {
    let width = WIDTH.min(area.width.saturating_sub(2)).max(20.min(area.width));
    let lines = picker.body_lines();
    // Title, gap, search, gap, the body, gap, keys.
    let body_h = (lines.len().max(1).min(u16::MAX as usize) as u16).min(MAX_BODY).min(area.height.saturating_sub(8)).max(1);
    let height = (body_h + 6).min(area.height);
    let frame = Rect::new(area.x + area.width.saturating_sub(width) / 2, area.y + area.height.saturating_sub(height) / 3, width, height);
    // Keep the lit row among the lines drawn, with its heading when it is
    // the first of its section.
    if let Some(line) = lines.iter().position(|l| *l == BodyLine::Row(picker.at)) {
        let first = if line > 0 && matches!(lines[line - 1], BodyLine::Head(_)) { line - 1 } else { line };
        if first < picker.top {
            picker.top = first;
        } else if line >= picker.top + body_h as usize {
            picker.top = line + 1 - body_h as usize;
        }
    }
    picker.top = picker.top.min(lines.len().saturating_sub(body_h as usize));
    let body = Rect::new(frame.x, frame.y + 4, width, body_h);
    let rows = lines
        .iter()
        .enumerate()
        .skip(picker.top)
        .take(body_h as usize)
        .filter_map(|(i, line)| match line {
            BodyLine::Row(row) => Some((Rect::new(body.x, body.y + (i - picker.top) as u16, width, 1), *row)),
            _ => None,
        })
        .collect();
    PickerLayout {
        frame,
        close: Rect::new(frame.right().saturating_sub(5), frame.y, 4, 1),
        filter: Rect::new(frame.x + 1, frame.y + 2, width.saturating_sub(2), 1),
        body,
        rows,
        keys: Rect::new(frame.x + 1, frame.bottom().saturating_sub(1), width.saturating_sub(2), 1),
    }
}

/// Paint the window. Returns where the terminal's cursor goes (the end of
/// what was typed to search).
pub fn draw(buf: &mut Buffer, theme: &Theme, picker: &Picker, layout: &PickerLayout) -> (u16, u16) {
    let r = layout.frame;
    let back = Some(panel(theme));
    fill(buf, r, style(theme, theme.ink, back));
    put(buf, r.x + 1, r.y, &picker.title, r.width.saturating_sub(7), style(theme, theme.ink, back).add_modifier(Modifier::BOLD));
    put(buf, layout.close.x, layout.close.y, "esc", 3, style(theme, theme.faint, back));

    let f = layout.filter;
    let cursor = if picker.filter.is_empty() {
        put(buf, f.x, f.y, "Type to search", f.width, style(theme, theme.faint, back));
        (f.x, f.y)
    } else {
        let shown = fit_end(&picker.filter, f.width.saturating_sub(1) as usize);
        (f.x + put(buf, f.x, f.y, &shown, f.width, style(theme, theme.ink, back)), f.y)
    };

    let sections = picker.sections_shown();
    let rows = picker.shown();
    let body = layout.body;
    for (i, line) in picker.body_lines().iter().enumerate().skip(picker.top).take(body.height as usize) {
        let y = body.y + (i - picker.top) as u16;
        match line {
            BodyLine::Blank => {}
            BodyLine::Head(n) => {
                let head = sections[*n].head.as_deref().unwrap_or_default();
                put(buf, body.x + 1, y, head, body.width.saturating_sub(2), style(theme, theme.accent, back));
            }
            BodyLine::Row(n) => {
                let Some(row) = rows.get(*n) else { continue };
                let lit = *n == picker.at;
                // The lit row is a solid bar in the accent, its words in the
                // background's colour: it reads at a glance in every theme.
                let (ink, quiet, bg) = if lit { (theme.bg, theme.bg, Some(theme.accent)) } else { (theme.ink, theme.dim, back) };
                if lit {
                    fill(buf, Rect::new(body.x, y, body.width, 1), style(theme, ink, bg));
                }
                let mark = if lit { theme.bg } else { super::chat::OUTCOME_GOOD };
                put(buf, body.x + 1, y, if row.current { "●" } else { " " }, 1, style(theme, mark, bg));
                let detail_w = (row.detail.width() as u16).min(body.width / 2);
                let title_w = body.width.saturating_sub(detail_w + 6);
                put(buf, body.x + 3, y, &row.title, title_w, style(theme, ink, bg));
                put(buf, body.right().saturating_sub(detail_w + 2), y, &row.detail, detail_w, style(theme, quiet, bg));
            }
        }
    }
    if picker.sections.is_none() {
        put(buf, body.x + 1, body.y, "Reading…", body.width.saturating_sub(2), style(theme, theme.faint, back));
    } else if let Some(line) = picker.empty_line() {
        put(buf, body.x + 1, body.y, &line, body.width.saturating_sub(2), style(theme, theme.dim, back));
    }

    let k = layout.keys;
    let used = put(buf, k.x, k.y, &picker.keys, k.width, style(theme, theme.faint, back));
    // How far down the list this is, when it does not all fit.
    if rows.len() > layout.rows.len() {
        let place = format!("{} of {}", picker.at + 1, rows.len());
        let pw = place.width() as u16;
        if used + pw + 2 < k.width {
            put(buf, k.right() - pw, k.y, &place, pw, style(theme, theme.faint, back));
        }
    }
    cursor
}

/// Which row, if any, is at (x, y).
pub fn row_at(layout: &PickerLayout, x: u16, y: u16) -> Option<usize> {
    layout.rows.iter().find(|(r, _)| r.contains((x, y).into())).map(|(_, row)| *row)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, title: &str, detail: &str) -> Row {
        Row { id: id.into(), title: title.into(), detail: detail.into(), current: false }
    }

    fn many(n: usize) -> Vec<Section> {
        vec![Section { head: Some("Recent".into()), rows: (0..n).map(|i| row(&format!("id{i}"), &format!("Chat number {i}"), &format!("{i}h"))).collect() }]
    }

    fn chats() -> Picker {
        Picker::new(Kind::Chats, "Chats in this project", "↑↓ move · Enter open · Esc close")
    }

    #[test]
    fn typing_searches_by_every_word_in_any_order_and_drops_the_headings() {
        let mut p = chats();
        p.show(vec![
            Section { head: Some("Pinned".into()), rows: vec![row("a", "Fix the terminal scroll", "2h")] },
            Section { head: Some("Recent".into()), rows: vec![row("b", "Scroll bug in the window", "3d")] },
        ]);
        assert_eq!(p.body_lines().len(), 5, "two headings, two rows, a gap between the sections");
        p.type_text("scroll TERMINAL");
        assert_eq!(p.chosen().map(|r| r.id), Some("a".to_string()));
        assert_eq!(p.body_lines(), [BodyLine::Row(0)]);
        p.type_text("zzz");
        assert_eq!(p.chosen(), None);
        assert_eq!(p.empty_line().as_deref(), Some("Nothing matches “scroll TERMINALzzz”."));
    }

    /// The model list: a search looks through every model, whichever page is
    /// open, and never offers the rows that only move between pages.
    #[test]
    fn a_search_can_look_through_more_than_the_page() {
        let mut p = Picker::new(Kind::Models, "Model for this chat", "");
        p.show(vec![Section { head: None, rows: vec![row("verda:flash", "DeepSeek V4.1 Flash", "262K  Verda"), row("page:all", "All providers", "7 ›")] }]);
        p.search_through(vec![row("verda:flash", "DeepSeek V4.1 Flash", "262K  Verda"), row("codex:sol", "GPT-6.1 Sol", "400K  Codex")]);
        p.type_text("codex");
        assert_eq!(p.chosen().map(|r| r.id), Some("codex:sol".to_string()));
        p.backspace();
        p.type_text("prov");
        assert_eq!(p.chosen(), None, "“All providers” is a way to another page, not a model");
    }

    /// The chat list is read in the background. A search typed while it
    /// still said "Reading…" used to be thrown away when the rows arrived.
    #[test]
    fn a_search_typed_before_the_rows_arrive_is_kept() {
        let mut p = chats();
        p.type_text("scroll");
        p.show(vec![Section { head: None, rows: vec![row("a", "Native terminal", "now"), row("b", "Scroll bug", "3d")] }]);
        assert_eq!(p.filter(), "scroll");
        assert_eq!(p.chosen().map(|r| r.id), Some("b".to_string()));
    }

    #[test]
    fn the_lit_row_starts_on_the_current_one_and_stays_in_view() {
        let mut p = chats();
        let mut sections = many(30);
        sections[0].rows[17].current = true;
        p.show(sections);
        assert_eq!(p.chosen().map(|r| r.id), Some("id17".to_string()));
        let l = layout(Rect::new(0, 0, 100, 40), &mut p);
        assert_eq!(l.body.height, MAX_BODY);
        assert!(l.rows.iter().any(|(_, row)| *row == 17), "scrolled far enough to show it");
        p.step(-100);
        let l = layout(Rect::new(0, 0, 100, 40), &mut p);
        assert_eq!((p.at, p.top), (0, 0), "back at the top, heading included");
        assert_eq!(l.rows[0], (Rect::new(l.frame.x, l.body.y + 1, l.frame.width, 1), 0));
        p.step(1000);
        assert_eq!(p.at, 29, "stops at the last row");
    }

    #[test]
    fn a_short_terminal_gets_fewer_rows_and_the_window_still_fits() {
        let mut p = chats();
        p.show(many(30));
        let area = Rect::new(0, 0, 60, 12);
        let l = layout(area, &mut p);
        assert_eq!(l.body.height, 4);
        assert!(l.frame.bottom() <= area.bottom() && l.frame.right() <= area.right());
        assert!(l.keys.y > l.body.bottom() - 1);
    }

    #[test]
    fn the_mouse_lights_the_row_it_is_on() {
        let mut p = chats();
        p.show(many(5));
        let l = layout(Rect::new(0, 0, 100, 40), &mut p);
        let (rect, hit) = l.rows[3];
        assert_eq!(row_at(&l, rect.x + 4, rect.y), Some(hit));
        p.light(hit);
        assert_eq!(p.chosen().map(|r| r.id), Some("id3".to_string()));
        assert_eq!(row_at(&l, 0, 0), None);
    }

    #[test]
    fn it_says_why_there_is_nothing_to_pick() {
        let mut p = chats();
        assert_eq!(p.empty_line(), None, "still reading");
        p.show(Vec::new());
        assert!(p.empty_line().unwrap().starts_with("No chats in this project yet"));
        p.fail("Aurora could not read this project's chats: disk".into());
        assert_eq!(p.empty_line().as_deref(), Some("Aurora could not read this project's chats: disk"));
    }

    /// A switch flipped in Settings: the row says so, and the lit row does
    /// not jump back to the top.
    #[test]
    fn refreshed_rows_keep_the_lit_row() {
        let mut p = Picker::new(Kind::Settings, "Settings", "");
        p.show(vec![Section { head: None, rows: vec![row("mouse", "Mouse", "On"), row("motion", "Motion", "On")] }]);
        p.step(1);
        p.refresh(vec![Section { head: None, rows: vec![row("mouse", "Mouse", "On"), row("motion", "Motion", "Off")] }]);
        assert_eq!(p.chosen().map(|r| (r.id, r.detail)), Some(("motion".to_string(), "Off".to_string())));
    }
}
