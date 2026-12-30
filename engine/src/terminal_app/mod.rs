//! The Aurora terminal app (`aurora --cli`): the window's home screen in a
//! terminal, then the chat.
//!
//! A screen over the engine, never a second agent loop: it draws and it
//! sends; turns are built and run by the engine (`DOCS/rust-core-extraction.md`,
//! `.knowledge/knowledge.md` 2026-12-09 "Terminal app plan"). Since 2026-12-10
//! that engine runs inside this process, started with the same `start_engine`
//! the desktop window uses, with no local web address in between. Designs:
//! `Documents/aurora-terminal-start-designs.html` (layout 01),
//! `Documents/aurora-terminal-palette-designs.html` (palette 02, "aurora") and
//! `Documents/aurora-terminal-interactive-designs.html` (how it is operated).
//!
//! - [`theme`]: the five built-in themes and `~/.aurora/terminal.yaml`
//! - [`switches`]: this screen's own settings, in the same file
//! - [`wordmark`]: the big "aurora" in half blocks, with its passing light
//! - [`paint`]: text cut to a width, a filled area, a dimmed screen
//! - [`home`]: where everything on the start screen goes, and painting it
//! - [`composer`]: the message's text (several lines) and pasted pictures
//! - [`message_box`]: the box both screens draw the message in
//! - [`commands`]: the `/` commands and their list
//! - [`clipboard`]: a picture from the clipboard
//! - [`data`]: project, model, mode and starter rows, read from Aurora's files
//! - [`models`]: the model list, in the desktop app's order
//! - [`engine`]: this app's own engine: starting it, its events, sending and stopping
//! - [`transcript`]: turns and their steps, from live events or a saved chat
//! - [`chat`]: the chat screen: the turns, the answer's Markdown, the bottom line
//! - [`card`]: the work card inside a turn: its rows, headings and folded lines
//! - [`checklist`]: the agent's checklist, in the chat's corner
//! - [`target`]: everything on screen that can be clicked
//! - [`picker`]: the one window every choice opens in
//! - [`reader`]: the window for reading something long, and the help page
//! - [`selection`]: text selected by dragging the mouse, copied on release
//! - [`screen`]: keeping the engine's own prints off the drawn screen
//! - [`app`]: state, and what keys, clicks and pastes do

mod app;
mod card;
mod chat;
mod checklist;
mod clipboard;
mod commands;
mod composer;
mod data;
mod engine;
mod home;
mod message_box;
mod models;
mod paint;
mod picker;
mod reader;
mod screen;
#[cfg(test)]
mod screens;
mod selection;
mod switches;
mod target;
#[cfg(test)]
pub(crate) mod testing;
mod theme;
mod transcript;
mod wordmark;

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event};
use crossterm::execute;
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::Terminal;

use crate::cli_delegate::run::exit;

/// Redraw often only while something moves (the wordmark's light, a running
/// turn's spinner and clocks); idle otherwise.
const FAST: Duration = Duration::from_millis(40);
const IDLE: Duration = Duration::from_millis(250);
/// The most events taken in one frame, so a huge paste cannot hold the
/// screen still while it is read.
const BATCH: usize = 20_000;
/// The smallest terminal (columns, rows) the screens are laid out for.
/// Under it the parts no longer fit inside each other, so nothing is drawn
/// but a line saying so.
const MIN_SIZE: (u16, u16) = (40, 12);

type Screen = Terminal<CrosstermBackend<screen::Out>>;

/// `aurora --cli [path]`.
pub fn run(path: Option<PathBuf>) -> i32 {
    if !io::IsTerminal::is_terminal(&io::stdout()) {
        eprintln!("aurora --cli needs a terminal. For scripted use, see `aurora agent --json`.");
        return exit::USAGE;
    }
    // Log lines go to aurora.log only from here on: printed, they would land
    // on top of the screen. Back on once the terminal is handed back.
    crate::logging::mirror_to_terminal(false);
    // This process runs an engine, so it keeps a log and records a panic the
    // way the desktop app and `aurora serve` do.
    crate::logging::init();
    let workspace = match crate::cli_delegate::run::resolve_workspace(path.as_deref()) {
        Ok(path) => path,
        Err(message) => {
            eprintln!("{message}");
            return exit::USAGE;
        }
    };
    let mut app = app::App::new(data::HomeData::load(&workspace), theme::Themes::load(), switches::Switches::load());

    let (mut terminal, hold) = match enter() {
        Ok(entered) => entered,
        Err(error) => {
            leave();
            eprintln!("could not start the terminal app: {error}");
            return exit::USAGE;
        }
    };
    app.start_engine();
    let result = event_loop(&mut terminal, &hold, &mut app);
    drop(terminal);
    leave();
    // Quitting stops a running turn and waits a moment for it to save; say
    // so, or the shell prompt just seems slow to come back.
    if app.running().is_some() {
        eprintln!("Stopping the running turn…");
    }
    drop(app);
    crate::logging::mirror_to_terminal(true);
    match result {
        Ok(()) => exit::OK,
        Err(error) => {
            eprintln!("the terminal app stopped: {error}");
            exit::USAGE
        }
    }
}

/// Draw one frame and send it to the terminal as one piece
/// ([`screen::FrameHold`]).
fn draw_frame(terminal: &mut Screen, hold: &screen::FrameHold, render: impl FnOnce(&mut ratatui::Frame)) -> io::Result<()> {
    hold.begin(terminal.backend_mut())?;
    let drawn = terminal.draw(render).map(|_| ());
    // Sent even when the drawing failed, so the hold is never left on.
    let sent = hold.end(terminal.backend_mut());
    drawn.and(sent)
}

fn event_loop(terminal: &mut Screen, hold: &screen::FrameHold, app: &mut app::App) -> io::Result<()> {
    let opened = std::time::Instant::now();
    // Whether the app has the mouse now. It starts without it; the switch in
    // `/settings` gives it and takes it back while the app runs.
    let mut has_mouse = false;
    loop {
        app.pump();
        if app.switches.mouse != has_mouse {
            has_mouse = app.switches.mouse;
            if has_mouse {
                execute!(terminal.backend_mut(), EnableMouseCapture)?;
            } else {
                execute!(terminal.backend_mut(), DisableMouseCapture)?;
            }
        }
        let size = terminal.size()?;
        let area = Rect::new(0, 0, size.width, size.height);
        // Too small to lay the screen out in: say so and wait for more room.
        // The turn, if one runs, runs on.
        if area.width < MIN_SIZE.0 || area.height < MIN_SIZE.1 {
            draw_frame(terminal, hold, |frame| draw_too_small(frame, app))?;
            if wants_to_quit(&read_events(IDLE)?) {
                return Ok(());
            }
            continue;
        }
        let ms = app.spin_ms(opened.elapsed().as_millis());
        if app.selection.is_some_and(|selection| selection.over()) {
            app.selection = None;
        }
        // The window, when one is open, goes over whichever screen is behind
        // it and owns the input.
        let window = window_layout(app, area);
        // Text a finished drag covered, read off the frame as it is drawn.
        let mut selected = None;
        match app.screen {
            app::Screen::Home => {
                let layout = home::layout(area, app.data.starters.len(), &app.composer);
                let extras = home::extras(&layout, app, area);
                app.set_text_cols(message_box::text_cols(layout.input.frame.width));
                draw_frame(terminal, hold, |frame| {
                    home::draw(frame, app, &layout, &extras);
                    draw_window(frame, app, window.as_ref());
                    selected = draw_selection(frame, app);
                })?;
                if let Some(text) = selected {
                    app.copy_selected(text);
                    continue;
                }
                let lit = app.light_ms().is_some_and(wordmark::is_lit);
                let events = read_events(if lit || app.engine_starting() || app.selection.is_some() { FAST } else { IDLE })?;
                app.on_events(events, &app::Placed::Home(&layout, &extras), window.as_ref());
            }
            app::Screen::Chat => {
                let layout = chat::layout(area, app, ms);
                app.set_text_cols(message_box::text_cols(layout.input.frame.width));
                draw_frame(terminal, hold, |frame| {
                    chat::draw(frame, app, &layout);
                    draw_window(frame, app, window.as_ref());
                    selected = draw_selection(frame, app);
                })?;
                if let Some(text) = selected {
                    app.copy_selected(text);
                    continue;
                }
                // The spinner and clocks move while Aurora works.
                let moving = app.running().is_some() || app.engine_starting() || app.selection.is_some();
                let events = read_events(if moving { FAST } else { IDLE })?;
                app.on_events(events, &app::Placed::Chat(&layout), window.as_ref());
            }
        }
        app.deliver();
        if app.should_quit {
            return Ok(());
        }
    }
}

/// Where the open window goes this frame.
fn window_layout(app: &mut app::App, area: Rect) -> Option<app::WindowLayout> {
    match app.window.as_mut()? {
        app::Window::List(picker) => Some(app::WindowLayout::List(picker::layout(area, picker))),
        app::Window::Reader { reader, .. } => Some(app::WindowLayout::Reader(reader::layout(area, reader))),
    }
}

/// The open window, drawn last: the screen behind it is pushed into the
/// background, and the cursor goes where the window types (a list's search
/// line) or away (a reader has nothing to type in).
fn draw_window(frame: &mut ratatui::Frame, app: &app::App, layout: Option<&app::WindowLayout>) {
    let theme = app.themes.theme();
    match (&app.window, layout) {
        (Some(app::Window::List(picker)), Some(app::WindowLayout::List(layout))) => {
            let area = frame.area();
            paint::dim(frame.buffer_mut(), area, theme);
            let cursor = picker::draw(frame.buffer_mut(), theme, picker, layout);
            frame.set_cursor_position(cursor);
        }
        (Some(app::Window::Reader { reader, .. }), Some(app::WindowLayout::Reader(layout))) => {
            let area = frame.area();
            paint::dim(frame.buffer_mut(), area, theme);
            reader::draw(frame.buffer_mut(), theme, reader, layout);
            frame.set_cursor_position((layout.frame.x + 1, layout.frame.bottom().saturating_sub(1)));
        }
        _ => {}
    }
}

/// Light the text a drag is over, last of all, and hand back what a
/// finished drag covered ([`selection::Selection`]).
fn draw_selection(frame: &mut ratatui::Frame, app: &app::App) -> Option<String> {
    let selection = app.selection.as_ref()?;
    let text = selection.take(frame.buffer_mut());
    selection.paint(frame.buffer_mut());
    text
}

/// The whole screen when the terminal is smaller than [`MIN_SIZE`].
fn draw_too_small(frame: &mut ratatui::Frame, app: &app::App) {
    let theme = app.themes.theme();
    let area = frame.area();
    let buf = frame.buffer_mut();
    paint::fill(buf, area, paint::style(theme, theme.dim, None));
    let lines = [format!("Aurora needs a window of at least {} × {}.", MIN_SIZE.0, MIN_SIZE.1), "Make this one larger. Ctrl+C quits.".to_string()];
    for (row, line) in lines.iter().enumerate().take(area.height as usize) {
        paint::put(buf, area.x, area.y + row as u16, line, area.width, paint::style(theme, theme.dim, None));
    }
}

/// Ctrl+C among `events`: the one key a screen too small to draw listens to.
fn wants_to_quit(events: &[Event]) -> bool {
    use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};
    events.iter().any(|event| matches!(event, Event::Key(key) if key.kind != KeyEventKind::Release && key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)))
}

/// Wait up to `wait` for input, then take everything that is already there:
/// a paste is many keys at once, and the app tells it from typing by that
/// (`App::on_events`).
fn read_events(wait: Duration) -> io::Result<Vec<Event>> {
    let mut events = Vec::new();
    if event::poll(wait)? {
        events.push(event::read()?);
        while events.len() < BATCH && event::poll(Duration::ZERO)? {
            events.push(event::read()?);
        }
    }
    Ok(events)
}

/// Take over the terminal: raw keys and the alternate screen, and keep the
/// engine's own prints off it ([`screen`]). The mouse is taken by the loop,
/// when its switch is on.
///
/// While the mouse is captured, a drag goes to the app, which selects and
/// copies the text itself ([`selection`]). Every mainstream terminal still
/// selects its own way with Shift held while dragging, and `/settings` gives
/// the mouse back to the terminal.
///
/// Away from Windows, bracketed paste too: a pasted block arrives whole. On
/// Windows the terminal library cannot read that, and switching it on would
/// only make the terminal wrap pastes in markers nobody strips, so a paste
/// arrives as keys and is recognised by how many come at once.
fn enter() -> io::Result<(Screen, screen::FrameHold)> {
    install_panic_restore();
    enable_raw_mode()?;
    let mut out = screen::out()?;
    execute!(out, EnterAlternateScreen)?;
    #[cfg(not(windows))]
    execute!(out, crossterm::event::EnableBracketedPaste)?;
    screen::keep_prints_off();
    let hold = out.hold();
    Ok((Terminal::new(CrosstermBackend::new(out))?, hold))
}

/// Give the terminal back, in the reverse order it was taken, so no mouse
/// reporting or paste markers follow the user back into their shell. Safe to
/// call when [`enter`] stopped half way, and from a panic.
fn leave() {
    screen::give_prints_back();
    let _ = disable_raw_mode();
    if let Ok(mut out) = screen::out() {
        #[cfg(not(windows))]
        let _ = execute!(out, crossterm::event::DisableBracketedPaste);
        let _ = execute!(out, DisableMouseCapture, LeaveAlternateScreen, crossterm::cursor::Show);
    }
}

/// A panic on the screen's own thread must not leave the shell with no echo
/// and no cursor, or its message in a file: restore first, then let the
/// panic report.
///
/// Only that thread. The engine's tasks run on other threads in this process,
/// and a panic in one of them is caught there and logged while the app keeps
/// running; restoring the terminal for it would tear the screen down under a
/// loop that is still drawing.
fn install_panic_restore() {
    let screen_thread = std::thread::current().id();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().id() == screen_thread {
            leave();
        }
        previous(info);
    }));
}
