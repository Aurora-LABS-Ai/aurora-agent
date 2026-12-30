//! What each key, click and paste does: the keys and the mouse go to the
//! open window when there is one, else to the command list, the screen's
//! targets and the message box.

use std::time::Instant;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

use crate::terminal_app::chat::{hit_at, text_region, ChatLayout};
use crate::terminal_app::commands::Command;
use crate::terminal_app::home::{starter_at, target_at};
use crate::terminal_app::message_box;
use crate::terminal_app::picker::{self, Kind};
use crate::terminal_app::reader::{self, Reader};
use crate::terminal_app::selection::{self, Selection};
use crate::terminal_app::target::Target;
use crate::terminal_app::transcript::{Outcome, CHAPTER};

use super::{App, Focus, Placed, Window, WindowLayout, PASTE_KEYS, PASTE_TAIL, QUIT_WITHIN};

impl App {
    // ── Input ────────────────────────────────────────────────────────────────

    /// Everything that arrived since the last frame, in order.
    ///
    /// Taken together because of pastes. On Windows a pasted block arrives as
    /// typed keys, its line breaks as Enter: handled one by one, a pasted log
    /// would send itself at its first line. Keys that arrive several at once
    /// were pasted, so their Enter is a line break and their Tab is spaces.
    pub fn on_events(&mut self, events: Vec<Event>, placed: &Placed, window: Option<&WindowLayout>) {
        let typed = events
            .iter()
            .filter(|event| match event {
                Event::Key(key) => {
                    key.kind != KeyEventKind::Release
                        && !key.modifiers.contains(KeyModifiers::CONTROL)
                        && matches!(key.code, KeyCode::Char(_) | KeyCode::Enter | KeyCode::Tab)
                }
                _ => false,
            })
            .count();
        if typed >= PASTE_KEYS {
            self.pasted_at = Some(Instant::now());
        }
        let pasting = self.pasted_at.is_some_and(|at| at.elapsed() < PASTE_TAIL);
        for event in events {
            match event {
                Event::Key(key) if pasting && self.pasted_key(key) => {}
                Event::Key(key) => self.on_key(key, placed, window),
                Event::Mouse(mouse) => self.on_mouse(mouse, placed, window),
                Event::Paste(text) => self.on_paste(&text),
                // A resize needs only the redraw.
                _ => {}
            }
        }
    }

    /// A key that is part of a paste: its Enter, its Tab and every letter of
    /// it are text and nothing else (a pasted "?" must not open the help
    /// page, a pasted "q" must not close a window). `false` for any other
    /// key, which is handled as usual.
    fn pasted_key(&mut self, key: KeyEvent) -> bool {
        if key.kind == KeyEventKind::Release || !key.modifiers.difference(KeyModifiers::SHIFT).is_empty() {
            return false;
        }
        let mut letter = [0u8; 4];
        let text: &str = match key.code {
            KeyCode::Enter => "\n",
            KeyCode::Tab => "\t",
            KeyCode::Char(c) => c.encode_utf8(&mut letter),
            _ => return false,
        };
        self.on_paste(text);
        true
    }

    pub fn on_paste(&mut self, text: &str) {
        match &mut self.window {
            // A list takes the first line as what to look for.
            Some(Window::List(picker)) => picker.type_text(text.lines().next().unwrap_or_default()),
            Some(Window::Reader { .. }) => {}
            None => {
                self.to_composer();
                self.composer.insert(text);
                self.edited();
            }
        }
    }

    /// The box's text changed: the command list follows it again.
    pub(super) fn edited(&mut self) {
        self.command_hidden = false;
        self.command_sel = 0;
    }

    pub fn on_key(&mut self, key: KeyEvent, placed: &Placed, window: Option<&WindowLayout>) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        if self.window.is_some() {
            return self.on_key_window(key, window);
        }
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        // Ctrl+Alt is AltGr: on many keyboards that is how @ { [ are typed.
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL) && !alt;
        let altgr = key.modifiers.contains(KeyModifiers::CONTROL) && alt;
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        if !matches!((key.code, ctrl), (KeyCode::Char('c'), true)) {
            self.quit_asked = None;
        }
        // The command list takes the keys that move in it and run it.
        if let Some(list) = self.command_list() {
            match key.code {
                KeyCode::Up => return self.command_sel = self.command_sel.saturating_sub(1),
                KeyCode::Down => return self.command_sel = (self.command_sel + 1).min(list.len().saturating_sub(1)),
                KeyCode::Enter | KeyCode::Tab if !shift && !alt => {
                    match list.get(self.command_sel) {
                        Some((command, _, _)) => self.run(*command, true),
                        // A name no command has: say so, and how to send
                        // the words as a message after all.
                        None => self.say(format!("There is no command {}. /help lists them; to send this as a message, put a space in front.", self.composer.text().trim())),
                    }
                    return;
                }
                KeyCode::Esc => return self.command_hidden = true,
                _ => {}
            }
        }
        let chat = match placed {
            Placed::Chat(layout) => Some(*layout),
            Placed::Home(..) => None,
        };
        match (key.code, ctrl) {
            (KeyCode::Char('c'), true) => self.ctrl_c(),
            (KeyCode::Char('t'), true) => {
                let result = self.themes.next();
                self.said_theme(result);
            }
            // Windows Terminal keeps Ctrl+V for its own paste, which hands
            // over text only, so a picture also comes in with Alt+V.
            (KeyCode::Char('v'), true) => self.paste_picture(),
            (KeyCode::Char('v'), false) if alt && !altgr => self.paste_picture(),
            (KeyCode::Char('w'), true) => {
                self.composer.delete_word();
                self.edited();
            }
            (KeyCode::Char('u'), true) => {
                self.composer.clear();
                self.edited();
            }
            (KeyCode::Char('j'), true) => self.newline(),
            (KeyCode::Char('b'), true) => self.to_background(),
            (KeyCode::Enter, _) if shift || alt => self.newline(),
            (KeyCode::Tab | KeyCode::BackTab, _) => self.mode = self.mode.toggled(),
            (KeyCode::Esc, _) => {
                // Whatever is open closes first; then Esc is the Stop button.
                if self.checklist.open {
                    self.checklist.open = false;
                } else if chat.is_none() || !self.stop() {
                    self.focus = Focus::Composer;
                    self.highlight = None;
                    self.hover = None;
                }
            }
            (KeyCode::PageUp, _) => {
                if let Some(layout) = chat {
                    self.scroll_by(layout.body.height.saturating_sub(2) as isize, layout);
                }
            }
            (KeyCode::PageDown, _) => {
                if let Some(layout) = chat {
                    self.scroll_by(-(layout.body.height.saturating_sub(2) as isize), layout);
                }
            }
            // Back to the newest line, when the box has nothing to move in.
            (KeyCode::End, _) if chat.is_some() && self.scroll > 0 && self.composer.is_empty() => self.scroll = 0,
            (KeyCode::Up, _) => self.up(chat),
            (KeyCode::Down, _) => self.down(chat),
            (KeyCode::Enter, _) => self.enter(chat.is_some()),
            // Only in a box with nothing in it at all: after a space, "?" is
            // the start of a message.
            (KeyCode::Char('?'), false) if self.composer.text().is_empty() && self.composer.images().is_empty() && !altgr => {
                self.window = Some(Window::Reader { reader: reader::help(), step: None });
            }
            (KeyCode::Char(c), false) if !alt || altgr => {
                self.to_composer();
                self.composer.insert(&c.to_string());
                self.edited();
            }
            (KeyCode::Backspace, _) => {
                self.to_composer();
                self.composer.backspace();
                self.edited();
            }
            (KeyCode::Delete, _) => {
                self.composer.delete();
                self.edited();
            }
            (KeyCode::Left, _) => self.composer.left(),
            (KeyCode::Right, _) => self.composer.right(),
            (KeyCode::Home, _) => self.composer.home(self.text_cols),
            (KeyCode::End, _) => self.composer.end(self.text_cols),
            _ => {}
        }
    }

    /// Keys while a window is open: all of them are the window's.
    fn on_key_window(&mut self, key: KeyEvent, layout: Option<&WindowLayout>) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT);
        if matches!(key.code, KeyCode::Esc) || matches!((key.code, ctrl), (KeyCode::Char('c'), true)) {
            self.window = None;
            return;
        }
        match self.window.as_mut() {
            Some(Window::Reader { reader, .. }) => {
                let Some(WindowLayout::Reader(layout)) = layout else { return };
                match key.code {
                    KeyCode::Enter | KeyCode::Char('q') => self.window = None,
                    KeyCode::Up => reader.scroll(-1, layout),
                    KeyCode::Down => reader.scroll(1, layout),
                    KeyCode::PageUp => reader.page(false, layout),
                    KeyCode::PageDown | KeyCode::Char(' ') => reader.page(true, layout),
                    KeyCode::Home => reader.to_end(false, layout),
                    KeyCode::End => reader.to_end(true, layout),
                    _ => {}
                }
            }
            Some(Window::List(picker)) => {
                let models = picker.kind == Kind::Models;
                let searching = !picker.filter().is_empty();
                match (key.code, ctrl) {
                    (KeyCode::Enter, _) => self.choose(),
                    (KeyCode::Char(' '), false) if picker.kind == Kind::Settings => self.choose(),
                    (KeyCode::Up, _) => picker.step(-1),
                    (KeyCode::Down, _) | (KeyCode::Tab, _) => picker.step(1),
                    (KeyCode::PageUp, _) => picker.step(-8),
                    (KeyCode::PageDown, _) => picker.step(8),
                    (KeyCode::Home, _) => picker.step(isize::MIN / 2),
                    (KeyCode::End, _) => picker.step(isize::MAX / 2),
                    // The model list's pages: → into the lit one, ← back out.
                    (KeyCode::Right, _) if models && picker.chosen().is_some_and(|row| row.id.starts_with("page:")) => self.choose(),
                    (KeyCode::Left, _) if models && !searching => self.model_back(),
                    (KeyCode::Backspace, _) if models && !searching => self.model_back(),
                    (KeyCode::Backspace, _) => picker.backspace(),
                    (KeyCode::Char(c), false) => picker.type_text(&c.to_string()),
                    _ => {}
                }
            }
            None => {}
        }
    }

    /// The mouse. The left button does two things, told apart when it is let
    /// go: let go where it went down, it is a click; dragged first, it
    /// selected text ([`Selection`]), which the next frame copies. So a click
    /// acts on the release, as buttons do everywhere.
    pub fn on_mouse(&mut self, mouse: MouseEvent, placed: &Placed, window: Option<&WindowLayout>) {
        let at = (mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.selection = Some(Selection::press(at, self.text_region(at, placed, window)));
                return;
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(selection) = self.selection.as_mut() {
                    selection.drag(at);
                }
                return;
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let clicked = self.selection.as_mut().filter(|selection| selection.held()).is_some_and(Selection::release);
                if !clicked {
                    return;
                }
                self.selection = None;
            }
            // The pointer moving with no button held, while a press is still
            // open: the button was let go outside the terminal's window.
            // What was dragged over is copied; a click it is not.
            MouseEventKind::Moved => {
                if let Some(selection) = self.selection.as_mut().filter(|selection| selection.held()) {
                    if selection.release() {
                        self.selection = None;
                    }
                }
            }
            _ => {}
        }
        if self.window.is_some() {
            return self.on_mouse_window(mouse, window);
        }
        match placed {
            Placed::Chat(layout) => {
                let target = hit_at(layout, at.0, at.1);
                match mouse.kind {
                    MouseEventKind::Moved => self.point_at(target),
                    MouseEventKind::ScrollUp => self.wheel(3, at, layout),
                    MouseEventKind::ScrollDown => self.wheel(-3, at, layout),
                    MouseEventKind::Up(MouseButton::Left) => match target {
                        Some(target) => self.click(target),
                        None => self.click_box(at, &layout.input),
                    },
                    _ => {}
                }
            }
            Placed::Home(layout, extras) => {
                let starter = starter_at(layout, at.0, at.1);
                let target = target_at(extras, at.0, at.1);
                match mouse.kind {
                    MouseEventKind::Moved => {
                        self.point_at(target);
                        if starter.is_some() || self.focus == Focus::Composer {
                            self.highlight = if target.is_some() { None } else { starter };
                        }
                    }
                    MouseEventKind::Up(MouseButton::Left) => match (target, starter) {
                        // The command list lies over the starter rows.
                        (Some(target), _) => self.click(target),
                        (None, Some(i)) => self.pick(i),
                        (None, None) => self.click_box(at, &layout.input),
                    },
                    _ => {}
                }
            }
        }
    }

    /// The part of the screen whose text a drag from `at` selects: inside
    /// the open window when there is one, else the screen's own parts.
    fn text_region(&self, at: (u16, u16), placed: &Placed, window: Option<&WindowLayout>) -> Option<Rect> {
        let inside = |part: Rect| part.contains(at.into()).then_some(part);
        if self.window.is_some() {
            return match window? {
                WindowLayout::List(layout) => inside(layout.body),
                WindowLayout::Reader(layout) => inside(layout.body),
            };
        }
        match placed {
            Placed::Chat(layout) => text_region(layout, at.0, at.1),
            Placed::Home(layout, _) => inside(layout.input.text).or_else(|| layout.starters.iter().copied().find_map(inside)).or_else(|| inside(layout.footer)),
        }
    }

    /// The frame was drawn and `text` is what the finished drag covered on
    /// it: put it on the clipboard and say so.
    pub fn copy_selected(&mut self, text: String) {
        if let Some(selection) = self.selection.as_mut() {
            selection.copied();
        }
        if text.trim().is_empty() {
            self.selection = None;
            return;
        }
        match (self.copy)(&text) {
            Ok(()) => self.say(selection::said(&text)),
            Err(error) => self.say(error),
        }
    }

    /// The pointer is on `target`: it is the lit one. On a row of the command
    /// list that is the list's own lit row, the one ↑ ↓ move, so the mouse
    /// and the keyboard never light two rows.
    fn point_at(&mut self, target: Option<Target>) {
        self.hover = target;
        if let Some(Target::Command(row)) = target {
            self.command_sel = row;
        }
    }

    /// A click in the message box puts the cursor there.
    fn click_box(&mut self, at: (u16, u16), input: &message_box::BoxLayout) {
        if !input.frame.contains(at.into()) {
            return;
        }
        self.to_composer();
        if input.text.contains(at.into()) {
            self.composer.place((at.0 - input.text.x) as usize, (at.1 - input.text.y) as usize, self.text_cols, input.text.height as usize);
        }
    }

    /// The mouse while a window is open: the window's, and a click beside it
    /// closes it.
    fn on_mouse_window(&mut self, mouse: MouseEvent, layout: Option<&WindowLayout>) {
        let at = (mouse.column, mouse.row);
        // A click: the button let go where it went down ([`Self::on_mouse`]).
        let pressed = mouse.kind == MouseEventKind::Up(MouseButton::Left);
        match (self.window.as_mut(), layout) {
            (Some(Window::List(picker)), Some(WindowLayout::List(layout))) => {
                let row = picker::row_at(layout, at.0, at.1);
                match mouse.kind {
                    MouseEventKind::Moved => {
                        if let Some(row) = row {
                            picker.light(row);
                        }
                    }
                    MouseEventKind::ScrollUp => picker.step(-1),
                    MouseEventKind::ScrollDown => picker.step(1),
                    _ if pressed && (layout.close.contains(at.into()) || !layout.frame.contains(at.into())) => self.window = None,
                    _ if pressed => {
                        if let Some(row) = row {
                            picker.light(row);
                            self.choose();
                        }
                    }
                    _ => {}
                }
            }
            (Some(Window::Reader { reader, .. }), Some(WindowLayout::Reader(layout))) => match mouse.kind {
                MouseEventKind::ScrollUp => reader.scroll(-3, layout),
                MouseEventKind::ScrollDown => reader.scroll(3, layout),
                _ if pressed && (layout.close.contains(at.into()) || !layout.frame.contains(at.into())) => self.window = None,
                _ => {}
            },
            _ => {}
        }
    }

    /// Run a target: what a click on it, or Enter with it lit, does.
    pub fn click(&mut self, target: Target) {
        match target {
            Target::Checklist => self.checklist.open = !self.checklist.open && !self.checklist.items.is_empty(),
            Target::Card(n) => {
                if let Some(turn) = self.turns.get_mut(n) {
                    turn.folded = !turn.folded;
                    self.toggled = Some(target);
                }
            }
            Target::Step(n, i) => {
                if let Some(step) = self.turns.get_mut(n).and_then(|t| t.steps.get_mut(i)) {
                    // A chapter's heading folds the rows under it; any other
                    // row opens what it holds.
                    if step.kind == CHAPTER {
                        step.folded = !step.folded;
                        self.toggled = Some(target);
                    } else if step.has_detail() {
                        step.open = !step.open;
                        self.toggled = Some(target);
                    }
                }
            }
            Target::Background => self.to_background(),
            Target::ShowAll(n, i) => {
                if let Some(step) = self.turns.get(n).and_then(|t| t.steps.get(i)) {
                    let name = if step.label.is_empty() { step.kind.clone() } else { format!("{} · {}", step.kind, step.label) };
                    let reader = Reader::new(name, step.detail.clone(), step.outcome == Outcome::Running);
                    self.window = Some(Window::Reader { reader, step: Some((n, i)) });
                }
            }
            Target::Mode => self.mode = self.mode.toggled(),
            Target::Model => self.open_models(),
            // In an empty box the click types the "/" for you. With a message
            // being written, the commands open as a window instead: the
            // message is not touched.
            Target::Slash => {
                if self.composer.text().trim().is_empty() {
                    self.to_composer();
                    self.composer.set("/");
                    self.edited();
                } else {
                    self.open_commands();
                }
            }
            Target::Help => self.window = Some(Window::Reader { reader: reader::help(), step: None }),
            Target::Command(i) => {
                if let Some((command, _, _)) = self.command_list().and_then(|list| list.get(i).copied()) {
                    self.run(command, true);
                }
            }
        }
    }

    /// Run a command. `typed`: its name is in the box and is taken out
    /// (pictures attached to the message stay); a command chosen from the
    /// window leaves the box as it is.
    pub(super) fn run(&mut self, command: Command, typed: bool) {
        if typed {
            self.composer.set("");
            self.edited();
        }
        match command {
            Command::Chats => self.open_chats(),
            Command::New => self.new_chat(),
            Command::Model => self.open_models(),
            Command::Mode => self.mode = self.mode.toggled(),
            Command::Theme => self.open_themes(),
            Command::Settings => self.open_settings(),
            Command::Help => self.window = Some(Window::Reader { reader: reader::help(), step: None }),
            Command::Quit => self.quit(),
        }
    }

    fn newline(&mut self) {
        self.to_composer();
        self.composer.newline();
        self.edited();
    }

    /// Ctrl+C: clear what is typed; then, with a turn running, ask once (a
    /// slip of the hand must not throw away ten minutes of work); then quit.
    fn ctrl_c(&mut self) {
        if !self.composer.is_empty() {
            self.composer.clear();
            self.edited();
            self.say("Cleared. Ctrl+C again to quit.");
        } else {
            self.quit();
        }
    }

    fn quit(&mut self) {
        let ask = self.switches.ask_before_quit && self.running().is_some();
        if ask && !self.quit_asked.is_some_and(|at| at.elapsed() < QUIT_WITHIN) {
            self.quit_asked = Some(Instant::now());
            self.say("Aurora is still working. Ask again to stop it and quit. Esc only stops it.");
        } else {
            self.should_quit = true;
        }
    }

    /// The wheel at `at`, `lines` up (or down when negative). Over the
    /// running card it scrolls the card's own area; at the area's first or
    /// newest step it goes on to the chat, as the app's work card hands the
    /// wheel on at its ends.
    fn wheel(&mut self, lines: isize, at: (u16, u16), layout: &ChatLayout) {
        if layout.card_area.is_some_and(|area| area.contains(at.into())) {
            let next = self.card_scroll.saturating_add_signed(lines).min(layout.card_max_scroll);
            if next != self.card_scroll {
                self.card_scroll = next;
                return;
            }
        }
        self.scroll_by(lines, layout);
    }

    fn scroll_by(&mut self, lines: isize, layout: &ChatLayout) {
        self.scroll = self.scroll.saturating_add_signed(lines).min(layout.max_scroll);
    }

    fn up(&mut self, chat: Option<&ChatLayout>) {
        match chat {
            Some(layout) if self.composer.is_empty() => self.walk(layout, false),
            Some(_) => {
                self.composer.up(self.text_cols);
            }
            None if self.focus == Focus::Composer => {
                self.composer.up(self.text_cols);
            }
            None => match self.highlight {
                Some(0) | None => {
                    self.focus = Focus::Composer;
                    self.highlight = None;
                }
                Some(i) => self.highlight = Some(i - 1),
            },
        }
    }

    fn down(&mut self, chat: Option<&ChatLayout>) {
        match chat {
            Some(layout) if self.composer.is_empty() => self.walk(layout, true),
            Some(_) => {
                self.composer.down(self.text_cols);
            }
            // Out of the box's last row, into the starter rows.
            None if self.focus == Focus::Composer && self.composer.down(self.text_cols) => {}
            None => {
                let count = self.data.starters.len();
                if count == 0 {
                    return;
                }
                self.focus = Focus::Starters;
                self.highlight = Some(match self.highlight {
                    None => 0,
                    Some(i) => (i + 1).min(count - 1),
                });
            }
        }
    }

    /// With the box empty, ↑ ↓ walk what is on screen to click: the
    /// checklist, then each card title and step.
    fn walk(&mut self, layout: &ChatLayout, down: bool) {
        let targets = &layout.walk;
        if targets.is_empty() {
            return;
        }
        let at = self.hover.and_then(|lit| targets.iter().position(|target| *target == lit));
        let next = match (down, at) {
            (false, None) => targets.len() - 1,
            (false, Some(i)) => i.saturating_sub(1),
            (true, None) => 0,
            (true, Some(i)) => (i + 1).min(targets.len() - 1),
        };
        self.hover = Some(targets[next]);
    }

    fn enter(&mut self, in_chat: bool) {
        if !in_chat && self.focus == Focus::Starters {
            if let Some(i) = self.highlight {
                self.pick(i);
            }
            return;
        }
        if self.composer.is_empty() {
            if let Some(target) = self.hover.filter(|_| in_chat) {
                self.click(target);
            }
            return;
        }
        // A message is already on its way to an engine that is still
        // starting (the bottom line says so): this one stays in the box
        // until that one has gone.
        if self.outbox.is_some() {
            return;
        }
        // The message leaves the box now, as it is: `deliver` hands it to
        // the engine, or puts it back if it cannot.
        self.outbox = Some(std::mem::take(&mut self.composer));
        self.edited();
    }

    fn to_composer(&mut self) {
        if self.focus == Focus::Starters {
            self.focus = Focus::Composer;
            self.highlight = None;
        }
    }

    /// A starter row fills the box with its prompt, as in the window.
    fn pick(&mut self, i: usize) {
        if let Some(starter) = self.data.starters.get(i) {
            self.composer.set(&starter.prompt);
            self.edited();
            self.focus = Focus::Composer;
            self.highlight = None;
        }
    }

    fn paste_picture(&mut self) {
        match super::super::clipboard::read_image() {
            Ok(Some(image)) => {
                let size = format!("{} × {}", image.width, image.height);
                self.composer.add_image(image);
                self.say(format!("Picture added as image {} ({size}). Backspace at the start removes it.", self.composer.images().len()));
            }
            Ok(None) => self.say("There is no picture on the clipboard. Text pastes with your terminal's own paste."),
            Err(error) => self.say(error),
        }
    }
}
