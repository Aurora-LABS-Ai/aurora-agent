//! The commands typed with `/`: the one door to every option.
//!
//! While the box holds `/` and the start of a name, the matching commands
//! are listed beside it; ↑ ↓ move, Enter, Tab or a click runs one, Esc puts
//! the list away and leaves the text. Design: card 01 of
//! `Documents/aurora-terminal-interactive-designs.html`.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;

use super::paint::{fill, panel, put, style};
use super::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Chats,
    New,
    Model,
    Mode,
    Theme,
    Settings,
    Help,
    Quit,
}

/// Every command, in the order the list shows them: what is used most first.
pub const ALL: &[(Command, &str, &str)] = &[
    (Command::Chats, "chats", "Open another chat of this project"),
    (Command::New, "new", "Start a new chat"),
    (Command::Model, "model", "Choose the model for this chat"),
    (Command::Mode, "mode", "Switch between Agent and Plan"),
    (Command::Theme, "theme", "Change the colours"),
    (Command::Settings, "settings", "Mouse, motion and other switches"),
    (Command::Help, "help", "Keys and commands"),
    (Command::Quit, "quit", "Leave Aurora"),
];

/// The list is at most this wide.
const WIDTH: u16 = 66;

/// The commands `text` is the start of: `Some` while the box holds a `/`
/// followed by nothing but letters, with every command for a bare `/`.
///
/// Anything else that starts with a slash is a message: a path
/// (`/usr/bin/foo`, `/tmp/a.log`), or a command's name with words after it.
/// A name no command has (`/zz`) is still `Some`, with nothing in it, so the
/// list can say so instead of the words going to the agent by mistake.
pub fn matching(text: &str) -> Option<Vec<(Command, &'static str, &'static str)>> {
    let typed = text.strip_prefix('/')?;
    if !typed.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let typed = typed.to_lowercase();
    Some(ALL.iter().copied().filter(|(_, name, _)| name.starts_with(&typed)).collect())
}

/// Which command is on the list's first row, when `rows` rows fit and there
/// are `count` commands: the lit one is always among those shown.
pub fn first_shown(lit: usize, rows: usize, count: usize) -> usize {
    (lit + 1).saturating_sub(rows).min(count.saturating_sub(rows))
}

/// Where the list goes: its rows, bottom-up from just above the box when
/// `above`, else top-down from just under it. One rect per command shown.
pub fn layout(count: usize, box_frame: Rect, above: bool, area: Rect) -> Vec<Rect> {
    let width = WIDTH.min(box_frame.width.saturating_sub(2));
    let x = box_frame.x + 1;
    let room = if above { box_frame.y.saturating_sub(area.y) } else { area.bottom().saturating_sub(box_frame.bottom() + 1) };
    let rows = (count.max(1).min(u16::MAX as usize) as u16).min(room);
    let top = if above { box_frame.y - rows } else { box_frame.bottom() };
    (0..rows).map(|i| Rect::new(x, top + i, width, 1)).collect()
}

/// Paint the list on `rows` (from [`layout`]), starting with command `first`
/// ([`first_shown`]). `lit` is the command ↑ ↓ moved to or the pointer is on:
/// one lit row for both.
pub fn draw(buf: &mut Buffer, theme: &Theme, commands: &[(Command, &str, &str)], rows: &[Rect], first: usize, lit: usize) {
    let back = Some(panel(theme));
    if commands.is_empty() {
        if let Some(row) = rows.first() {
            fill(buf, *row, style(theme, theme.faint, back));
            put(buf, row.x + 1, row.y, "No command starts with that. /help lists them.", row.width.saturating_sub(2), style(theme, theme.faint, back));
        }
        return;
    }
    for (i, (row, (_, name, what))) in rows.iter().zip(commands.iter().skip(first)).enumerate() {
        let on = first + i == lit;
        let (ink, quiet, bg) = if on { (theme.bg, theme.bg, Some(theme.accent)) } else { (theme.ink, theme.dim, back) };
        fill(buf, *row, style(theme, ink, bg));
        let mut name_style = style(theme, ink, bg);
        if on {
            name_style = name_style.add_modifier(Modifier::BOLD);
        }
        put(buf, row.x + 1, row.y, &format!("/{name}"), 12, name_style);
        put(buf, row.x + 14, row.y, what, row.width.saturating_sub(15), style(theme, quiet, bg));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Option<Vec<&'static str>> {
        matching(text).map(|list| list.into_iter().map(|(_, name, _)| name).collect())
    }

    #[test]
    fn a_slash_lists_everything_and_letters_narrow_it() {
        assert_eq!(names("/").map(|n| n.len()), Some(ALL.len()));
        assert_eq!(names("/m"), Some(vec!["model", "mode"]));
        assert_eq!(names("/MOD"), Some(vec!["model", "mode"]));
        assert_eq!(names("/zz"), Some(vec![]), "nothing matches: the list says so, it does not vanish");
    }

    #[test]
    fn ordinary_messages_are_not_commands() {
        assert_eq!(names("fix /src/main.rs"), None);
        assert_eq!(names("/model please"), None, "a space ends the name: this is a message");
        assert_eq!(names(""), None);
        // A path starts with a slash too. It used to be held back as a
        // command nobody had, and Enter did nothing.
        assert_eq!(names("/usr/bin/foo"), None);
        assert_eq!(names("/tmp/a.log"), None);
        assert_eq!(names("/v2"), None);
    }

    #[test]
    fn a_short_screen_shows_the_commands_around_the_lit_one() {
        assert_eq!(first_shown(0, 4, 8), 0);
        assert_eq!(first_shown(3, 4, 8), 0);
        assert_eq!(first_shown(4, 4, 8), 1, "the fifth command: the list moved down by one");
        assert_eq!(first_shown(7, 4, 8), 4);
        assert_eq!(first_shown(2, 8, 3), 0, "everything fits");
    }

    #[test]
    fn the_list_sits_against_the_box_and_never_leaves_the_screen() {
        let area = Rect::new(0, 0, 100, 30);
        let bottom_box = Rect::new(5, 23, 90, 5);
        let rows = layout(8, bottom_box, true, area);
        assert_eq!((rows.len(), rows[7].y, rows[0].y), (8, 22, 15), "grows up from the box");
        let mid_box = Rect::new(5, 10, 90, 5);
        let rows = layout(8, mid_box, false, area);
        assert_eq!((rows[0].y, rows.len()), (15, 8), "or down from it, on the start screen");
        assert_eq!(layout(8, Rect::new(5, 3, 90, 5), true, area).len(), 3, "as many as there is room for");
    }
}
