//! Tests for the app: keys, clicks and pastes against the screens as they
//! are laid out each frame.

use super::*;
use super::super::{chat, home};
use super::super::engine::Opened;
use super::super::picker::{self, Kind, Row, Section};
use super::super::reader;
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

fn app() -> App {
    App::for_tests()
}

const BIG: Rect = Rect::new(0, 0, 120, 34);

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

/// The open window's layout, as the loop computes it each frame.
fn window_layout(a: &mut App) -> Option<WindowLayout> {
    match a.window.as_mut() {
        Some(Window::List(picker)) => Some(WindowLayout::List(picker::layout(BIG, picker))),
        Some(Window::Reader { reader, .. }) => Some(WindowLayout::Reader(reader::layout(BIG, reader))),
        None => None,
    }
}

/// Press keys, each against a fresh layout of the screen that is up, as
/// the loop does.
fn keys(a: &mut App, keys: &[KeyEvent]) {
    for key in keys {
        let window = window_layout(a);
        match a.screen {
            Screen::Home => {
                let l = home::layout(BIG, a.data.starters.len(), &a.composer);
                let extras = home::extras(&l, a, BIG);
                a.on_key(*key, &Placed::Home(&l, &extras), window.as_ref());
            }
            Screen::Chat => {
                let l = chat::layout(BIG, a, None);
                a.on_key(*key, &Placed::Chat(&l), window.as_ref());
            }
        }
    }
}

fn type_text(a: &mut App, text: &str) {
    let typed: Vec<KeyEvent> = text.chars().map(|c| key(KeyCode::Char(c))).collect();
    keys(a, &typed);
}

fn mouse(kind: MouseEventKind, x: u16, y: u16) -> MouseEvent {
    MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE }
}

/// Click a cell of the chat screen: the left button down and up in place.
fn press(a: &mut App, x: u16, y: u16) {
    drag(a, (x, y), (x, y));
}

/// The left button down at `from`, moved to `to` while held, and let go.
fn drag(a: &mut App, from: (u16, u16), to: (u16, u16)) {
    let window = window_layout(a);
    let l = chat::layout(BIG, a, None);
    let placed = Placed::Chat(&l);
    a.on_mouse(mouse(MouseEventKind::Down(MouseButton::Left), from.0, from.1), &placed, window.as_ref());
    if to != from {
        a.on_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), to.0, to.1), &placed, window.as_ref());
    }
    a.on_mouse(mouse(MouseEventKind::Up(MouseButton::Left), to.0, to.1), &placed, window.as_ref());
}

/// What Enter sent, as the engine will get it.
fn sent(a: &App) -> Option<String> {
    a.outbox.as_ref().map(|message| message.text())
}

fn place_of(a: &mut App, target: Target) -> Rect {
    let l = chat::layout(BIG, a, None);
    l.hits.iter().find(|(_, t)| *t == target).unwrap_or_else(|| panic!("{target:?} is not on screen")).0
}

/// A finished turn with one edit step, and the chat on screen.
fn with_a_finished_turn(a: &mut App) {
    let mut turn = Turn::new("t1", "fix it", 0);
    turn.apply(&serde_json::json!({"type":"tool_use","id":"e","name":"file_edit","input":{"path":"a.rs","old_string":"x","new_string":"y"}}));
    turn.apply(&serde_json::json!({"type":"tool_execution_result","id":"e","name":"file_edit","input":{},"content":"ok","is_error":false}));
    turn.end(TurnState::Done);
    a.turns.push(turn);
    a.screen = Screen::Chat;
}

/// A turn still running whose thought already holds `lines` lines.
fn with_a_long_thought(a: &mut App, lines: usize) {
    let mut turn = Turn::new("t1", "think hard", 0);
    let text: Vec<String> = (1..=lines).map(|n| format!("thought line {n}")).collect();
    turn.apply(&serde_json::json!({"type":"thinking","text": text.join("\n")}));
    a.turns.push(turn);
    a.screen = Screen::Chat;
}

#[test]
fn arrows_walk_the_rows_and_enter_fills_the_box() {
    let mut a = app();
    keys(&mut a, &[key(KeyCode::Down), key(KeyCode::Down)]);
    assert_eq!((a.focus, a.highlight), (Focus::Starters, Some(1)));
    keys(&mut a, &[key(KeyCode::Enter)]);
    assert_eq!(a.composer.text(), "Do 1");
    assert_eq!((a.focus, a.highlight), (Focus::Composer, None));
    assert!(a.outbox.is_none(), "filling the box does not send");
    keys(&mut a, &[key(KeyCode::Enter)]);
    assert_eq!(sent(&a).as_deref(), Some("Do 1"));
    assert!(a.composer.is_empty(), "the message left the box when it was sent");
}

/// Enter used to copy the words and leave them in the box until the engine
/// took them. What was typed in that gap was wiped with the sent message,
/// and the chat showed the later words as the ones that were sent.
#[test]
fn what_is_typed_after_enter_is_the_next_message_not_part_of_the_sent_one() {
    let mut a = app();
    let l = home::layout(BIG, 4, &a.composer);
    let extras = home::extras(&l, &a, BIG);
    let placed = Placed::Home(&l, &extras);
    for event in [KeyCode::Char('h'), KeyCode::Char('i'), KeyCode::Enter, KeyCode::Char('x')] {
        a.on_events(vec![Event::Key(key(event))], &placed, None);
    }
    assert_eq!(sent(&a).as_deref(), Some("hi"));
    assert_eq!(a.composer.text(), "x", "typed since: still in the box");
    // The engine could not start: the message comes back, in front.
    let failed = a.outbox.take().unwrap();
    a.composer.put_back(failed);
    assert_eq!(a.composer.text(), "hi\nx");
}

#[test]
fn stepping_through_the_card_with_the_keyboard_opens_a_step() {
    let mut a = app();
    with_a_finished_turn(&mut a);
    keys(&mut a, &[key(KeyCode::Down)]);
    assert_eq!(a.hover(), Some(Target::Card(0)));
    keys(&mut a, &[key(KeyCode::Down)]);
    assert_eq!(a.hover(), Some(Target::Step(0, 0)));
    keys(&mut a, &[key(KeyCode::Enter)]);
    assert!(a.turns[0].steps[0].open, "the edit's diff opens");
    keys(&mut a, &[key(KeyCode::Up), key(KeyCode::Enter)]);
    assert!(a.turns[0].folded, "Enter on the title folds the card");
}

/// With words in the box, ↓ then Enter used to light a start-screen row
/// that is not on the chat screen and replace what was typed with its
/// prompt.
#[test]
fn in_a_chat_the_arrows_never_reach_the_start_screens_rows() {
    let mut a = app();
    with_a_finished_turn(&mut a);
    type_text(&mut a, "my own words");
    keys(&mut a, &[key(KeyCode::Down), key(KeyCode::Down), key(KeyCode::Enter)]);
    assert_eq!((a.focus, a.highlight), (Focus::Composer, None));
    assert_eq!(sent(&a).as_deref(), Some("my own words"), "Enter sent what was typed");
}

#[test]
fn typing_while_a_row_is_lit_goes_to_the_box() {
    let mut a = app();
    keys(&mut a, &[key(KeyCode::Down), key(KeyCode::Char('h'))]);
    assert_eq!((a.focus, a.composer.text().as_str()), (Focus::Composer, "h"));
}

#[test]
fn hover_and_click_use_the_same_rows_the_screen_drew() {
    let mut a = app();
    let l = home::layout(BIG, 4, &a.composer);
    let extras = home::extras(&l, &a, BIG);
    let row = l.starters[2];
    let at = |kind| mouse(kind, row.x + 5, row.y);
    a.on_mouse(at(MouseEventKind::Moved), &Placed::Home(&l, &extras), None);
    assert_eq!(a.highlight, Some(2));
    a.on_mouse(at(MouseEventKind::Down(MouseButton::Left)), &Placed::Home(&l, &extras), None);
    assert!(a.composer.is_empty(), "nothing happens until the button is let go");
    a.on_mouse(at(MouseEventKind::Up(MouseButton::Left)), &Placed::Home(&l, &extras), None);
    assert_eq!(a.composer.text(), "Do 2");
}

#[test]
fn tab_and_a_click_on_the_mode_switch_agent_and_plan() {
    let mut a = app();
    keys(&mut a, &[key(KeyCode::Tab)]);
    assert_eq!(a.mode, Mode::Plan);
    let l = home::layout(BIG, 4, &a.composer);
    let extras = home::extras(&l, &a, BIG);
    for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
        a.on_mouse(mouse(kind, l.input.mode.x, l.input.mode.y), &Placed::Home(&l, &extras), None);
    }
    assert_eq!(a.mode, Mode::Agent);
}

#[test]
fn ctrl_c_clears_first_then_quits() {
    let mut a = app();
    keys(&mut a, &[key(KeyCode::Char('x')), ctrl('c')]);
    assert!(!a.should_quit && a.composer.text().is_empty());
    keys(&mut a, &[ctrl('c')]);
    assert!(a.should_quit);
}

#[test]
fn quitting_asks_once_before_stopping_a_running_turn() {
    let mut a = app();
    a.turns.push(Turn::new("t1", "long job", 0));
    a.screen = Screen::Chat;
    keys(&mut a, &[ctrl('c')]);
    assert!(!a.should_quit, "the first press only asks");
    assert!(a.notice().unwrap().contains("Ask again"));
    keys(&mut a, &[key(KeyCode::Left), ctrl('c')]);
    assert!(!a.should_quit, "another key in between starts the asking over");
    keys(&mut a, &[ctrl('c')]);
    assert!(a.should_quit);

    // With the switch off, the first press quits.
    let mut a = app();
    a.switches.ask_before_quit = false;
    a.turns.push(Turn::new("t1", "long job", 0));
    a.screen = Screen::Chat;
    keys(&mut a, &[ctrl('c')]);
    assert!(a.should_quit);
}

#[test]
fn shift_enter_and_ctrl_j_start_a_new_line_and_the_arrows_move_through_the_lines() {
    let mut a = app();
    type_text(&mut a, "one");
    keys(&mut a, &[KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)]);
    type_text(&mut a, "two");
    keys(&mut a, &[ctrl('j')]);
    type_text(&mut a, "three");
    assert_eq!(a.composer.text(), "one\ntwo\nthree");
    assert!(a.outbox.is_none(), "a new line does not send");
    keys(&mut a, &[key(KeyCode::Up), key(KeyCode::Up), key(KeyCode::Up)]);
    assert_eq!(a.focus, Focus::Composer, "↑ on the first line stays in the box");
    keys(&mut a, &[key(KeyCode::Down), key(KeyCode::Down)]);
    assert_eq!(a.focus, Focus::Composer, "↓ moves down the lines first");
    keys(&mut a, &[key(KeyCode::Down)]);
    assert_eq!((a.focus, a.highlight), (Focus::Starters, Some(0)), "then out to the rows");
}

/// On Windows a paste arrives as typed keys. Its line breaks must stay in
/// the box, not send the message at its first line.
#[test]
fn a_paste_that_arrives_as_keys_keeps_its_lines_and_does_not_send() {
    let mut a = app();
    let l = home::layout(BIG, 4, &a.composer);
    let extras = home::extras(&l, &a, BIG);
    let placed = Placed::Home(&l, &extras);
    let mut pasted: Vec<Event> = "error: x".chars().map(|c| Event::Key(key(KeyCode::Char(c)))).collect();
    pasted.push(Event::Key(key(KeyCode::Enter)));
    pasted.push(Event::Key(key(KeyCode::Tab)));
    pasted.extend("at line 3".chars().map(|c| Event::Key(key(KeyCode::Char(c)))));
    a.on_events(pasted, &placed, None);
    assert_eq!(a.composer.text(), "error: x\n    at line 3");
    assert!(a.outbox.is_none());
    assert_eq!(a.mode, Mode::Agent, "a pasted tab is not the Agent/Plan key");
    // The paste's last line break, arriving on its own a moment later.
    a.on_events(vec![Event::Key(key(KeyCode::Enter))], &placed, None);
    assert!(a.outbox.is_none());
    // Typed by hand, later: Enter sends.
    a.pasted_at = Some(Instant::now() - Duration::from_secs(1));
    a.on_events(vec![Event::Key(key(KeyCode::Enter))], &placed, None);
    assert!(a.outbox.is_some());
}

#[test]
fn a_typed_enter_still_sends_and_a_typed_tab_still_switches_mode() {
    let mut a = app();
    let l = home::layout(BIG, 4, &a.composer);
    let extras = home::extras(&l, &a, BIG);
    let placed = Placed::Home(&l, &extras);
    a.on_events(vec![Event::Key(key(KeyCode::Char('h'))), Event::Key(key(KeyCode::Char('i')))], &placed, None);
    a.on_events(vec![Event::Key(key(KeyCode::Tab))], &placed, None);
    a.on_events(vec![Event::Key(key(KeyCode::Enter))], &placed, None);
    assert_eq!((a.mode, sent(&a).as_deref()), (Mode::Plan, Some("hi")));
}

#[test]
fn altgr_letters_are_typed_and_alt_letters_are_not() {
    let mut a = app();
    keys(&mut a, &[KeyEvent::new(KeyCode::Char('@'), KeyModifiers::CONTROL | KeyModifiers::ALT)]);
    keys(&mut a, &[KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT)]);
    assert_eq!(a.composer.text(), "@");
}

/// A long chat: scrolled up, the reader stays on the same lines while the
/// turn adds more, cannot scroll past the top, and gets back down in one
/// page instead of one per page they overshot.
#[test]
fn scrolling_holds_its_place_and_stops_at_the_top() {
    let mut a = app();
    with_a_finished_turn(&mut a);
    a.turns[0].answer = (0..200).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
    let l = chat::layout(BIG, &mut a, None);
    assert_eq!(a.scroll, 0);
    let top = l.max_scroll;
    assert!(top > 100);
    for _ in 0..40 {
        keys(&mut a, &[key(KeyCode::PageUp)]);
    }
    assert_eq!(a.scroll, top, "stopped at the top");
    keys(&mut a, &[key(KeyCode::PageDown)]);
    assert!(a.scroll < top, "one page down moves at once");

    let before = a.scroll;
    a.turns[0].answer.push_str("\nnew a\nnew b\nnew c");
    chat::layout(BIG, &mut a, None);
    assert_eq!(a.scroll, before + 3, "three new lines below: three further from the newest");

    keys(&mut a, &[key(KeyCode::End)]);
    assert_eq!(a.scroll, 0, "End goes back to the newest line");
}

/// Opening a step near the top while following the newest line pushed
/// the row itself off the top of the screen.
#[test]
fn a_row_opened_at_the_top_of_the_screen_stays_on_screen() {
    let mut a = app();
    with_a_finished_turn(&mut a);
    a.turns[0].steps[0].detail = (0..6).map(|i| format!("+line {i}")).collect();
    a.turns[0].answer = (0..24).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
    let l = chat::layout(BIG, &mut a, None);
    let (row, target) = *l.hits.iter().find(|(_, t)| *t == Target::Step(0, 0)).expect("the step is on screen");
    assert!(row.y <= l.body.y + 2, "near the top: {row:?}");
    a.click(target);
    let l = chat::layout(BIG, &mut a, None);
    assert!(l.hits.iter().any(|(_, t)| *t == target), "still on screen after opening");
}

/// Alvan, 2026-12-10: "the model thought for 2 minutes and it grew so
/// much I couldn't even go to the top". However long the thought, the
/// opened step is a few lines, and a click anywhere in it closes it.
#[test]
fn an_opened_step_stays_small_and_closes_on_a_click_anywhere_in_it() {
    let mut a = app();
    with_a_long_thought(&mut a, 300);
    let closed = chat::layout(BIG, &mut a, None).hits.len();
    let step = place_of(&mut a, Target::Step(0, 0));
    press(&mut a, step.x + 10, step.y);
    assert!(a.turns[0].steps[0].open);
    let l = chat::layout(BIG, &mut a, None);
    let its_lines: Vec<Rect> = l.hits.iter().filter(|(_, t)| *t == Target::Step(0, 0)).map(|(r, _)| *r).collect();
    assert_eq!(its_lines.len(), 1 + chat::OPEN_LINES, "its row and the newest lines, not all 300");
    assert_eq!(l.hits.len(), closed + chat::OPEN_LINES + 1, "and one line that offers the rest");
    // The last line of the opened text, far from the step's own row.
    let last = *its_lines.last().unwrap();
    press(&mut a, last.x + 30, last.y);
    assert!(!a.turns[0].steps[0].open, "a click inside the opened step closed it");
}

#[test]
fn show_all_opens_the_whole_step_in_a_reader_that_owns_the_keys() {
    let mut a = app();
    with_a_long_thought(&mut a, 300);
    a.click(Target::Step(0, 0));
    let more = place_of(&mut a, Target::ShowAll(0, 0));
    press(&mut a, more.x + 12, more.y);
    let Some(Window::Reader { reader, .. }) = &a.window else { panic!("the reader opened") };
    assert_eq!(reader.lines.len(), 300);
    // Typing and Enter are the reader's now: nothing reaches the box.
    type_text(&mut a, "x");
    assert!(a.composer.text().is_empty());
    keys(&mut a, &[key(KeyCode::Esc)]);
    assert!(a.window.is_none() && a.running().is_some(), "Esc closed the reader; it did not stop the turn");
    assert!(a.notice().is_none());
}

#[test]
fn a_running_card_folds_on_a_click_and_stays_folded() {
    let mut a = app();
    with_a_long_thought(&mut a, 3);
    let title = place_of(&mut a, Target::Card(0));
    press(&mut a, title.x + 6, title.y);
    assert!(a.turns[0].folded);
    a.turns[0].apply(&serde_json::json!({"type":"tool_use","id":"r","name":"file_read","input":{"path":"a.rs"}}));
    let l = chat::layout(BIG, &mut a, None);
    assert!(!l.hits.iter().any(|(_, t)| matches!(t, Target::Step(..))), "new steps do not reopen it");
}

#[test]
fn the_checklist_opens_from_its_corner_and_closes_on_a_click_anywhere_on_it() {
    let mut a = app();
    with_a_finished_turn(&mut a);
    a.checklist.set(&serde_json::json!([{"content":"One","status":"completed"},{"content":"Two","status":"in_progress","activeForm":"Doing two"}]));
    let pill = place_of(&mut a, Target::Checklist);
    assert_eq!((pill.y, pill.right()), (0, 114), "the top line's right corner");
    press(&mut a, pill.x + 2, pill.y);
    assert!(a.checklist.open);
    let l = chat::layout(BIG, &mut a, None);
    let open = l.hits.iter().find(|(r, t)| *t == Target::Checklist && r.height > 1).expect("the open list").0;
    press(&mut a, open.x + 3, open.bottom() - 1);
    assert!(!a.checklist.open, "a click on the open list closed it");
    // No list: nothing in the corner to click.
    a.checklist.set(&serde_json::json!([]));
    assert!(!chat::layout(BIG, &mut a, None).hits.iter().any(|(_, t)| *t == Target::Checklist));
}

#[test]
fn a_slash_lists_the_commands_and_enter_or_a_click_runs_one() {
    let mut a = app();
    type_text(&mut a, "/");
    assert_eq!(a.command_list().map(|list| list.len()), Some(commands::ALL.len()));
    type_text(&mut a, "th");
    keys(&mut a, &[key(KeyCode::Enter)]);
    assert!(matches!(&a.window, Some(Window::List(p)) if p.kind == Kind::Themes), "/th + Enter opened the themes");
    assert!(a.composer.text().is_empty() && a.outbox.is_none(), "the command was run, not sent as a message");
    keys(&mut a, &[key(KeyCode::Down), key(KeyCode::Enter)]);
    assert_eq!(a.themes.current, 1, "the second theme was chosen");
    assert!(a.window.is_none());

    // The mouse: a click on a row of the list.
    with_a_finished_turn(&mut a);
    type_text(&mut a, "/");
    let help = commands::ALL.iter().position(|(c, _, _)| *c == Command::Help).unwrap();
    let row = place_of(&mut a, Target::Command(help));
    press(&mut a, row.x + 3, row.y);
    assert!(matches!(&a.window, Some(Window::Reader { step: None, .. })), "the help page");
}

#[test]
fn esc_puts_the_command_list_away_and_typing_brings_it_back() {
    let mut a = app();
    type_text(&mut a, "/mo");
    keys(&mut a, &[key(KeyCode::Esc)]);
    assert_eq!((a.command_list(), a.composer.text().as_str()), (None, "/mo"), "the text stays");
    type_text(&mut a, "d");
    assert_eq!(a.command_list().map(|list| list.len()), Some(2), "/mod: model and mode");
    keys(&mut a, &[key(KeyCode::Down), key(KeyCode::Tab)]);
    assert_eq!(a.mode, Mode::Plan, "Tab ran the lit command (/mode); it did not also flip the mode a second time");
}

#[test]
fn the_model_list_is_in_the_apps_order_and_its_pages_open_and_close() {
    let mut a = app();
    a.click(Target::Model);
    let titles = |a: &mut App| -> Vec<String> {
        let Some(Window::List(picker)) = a.window.as_mut() else { panic!("the model list is open") };
        let mut out = Vec::new();
        let start = picker.chosen();
        picker.step(isize::MIN / 2);
        loop {
            let row = picker.chosen().expect("a row");
            out.push(row.title.clone());
            picker.step(1);
            if picker.chosen() == Some(row) {
                break;
            }
        }
        picker.step(isize::MIN / 2);
        while picker.chosen() != start {
            picker.step(1);
        }
        out
    };
    assert_eq!(titles(&mut a), ["DeepSeek V4.1 Flash", "GPT-6.1 Sol", "All providers"], "this chat's model, the most used, the way to the rest");
    keys(&mut a, &[key(KeyCode::End), key(KeyCode::Right)]);
    assert_eq!(titles(&mut a), ["‹ Most used", "Codex", "Verda"], "every provider, in Settings' order");
    keys(&mut a, &[key(KeyCode::End), key(KeyCode::Enter)]);
    assert_eq!(titles(&mut a), ["‹ All providers", "DeepSeek V4.1 Flash", "Kimi K3.1 Pro"]);
    keys(&mut a, &[key(KeyCode::Left), key(KeyCode::Left)]);
    assert_eq!(titles(&mut a).len(), 3, "← twice: back on the first page");
    // A search looks through every provider, whichever page is open.
    type_text(&mut a, "kimi");
    keys(&mut a, &[key(KeyCode::Enter)]);
    assert!(a.window.is_none());
    assert_eq!(a.picked_model.as_deref(), Some("verda:kimi"));
    assert_eq!(a.model_line(), Ok(("Model verda:kimi", None)), "the box names the picked model");
    assert!(a.outbox.is_none(), "Enter chose the row; it sent nothing");
}

#[test]
fn a_window_takes_every_key_and_a_click_beside_it_closes_it() {
    let mut a = app();
    a.turns.push(Turn::new("t1", "long job", 0));
    a.screen = Screen::Chat;
    a.click(Target::Model);
    keys(&mut a, &[key(KeyCode::Tab), key(KeyCode::Char('?'))]);
    assert_eq!(a.mode, Mode::Agent, "Tab moved in the list; it did not switch the mode behind it");
    assert!(matches!(&a.window, Some(Window::List(_))), "? was typed into the search, not opened as help");
    keys(&mut a, &[key(KeyCode::Esc)]);
    assert!(a.window.is_none());
    assert!(a.running().is_some() && a.notice().is_none(), "Esc closed the list; the turn was not stopped");
    a.click(Target::Model);
    press(&mut a, 1, 1);
    assert!(a.window.is_none(), "a click beside the window closed it");
    assert_eq!(a.hover(), None, "and did nothing to what was under it");
}

#[test]
fn a_switch_flips_in_settings_and_the_window_stays() {
    let mut a = app();
    type_text(&mut a, "/set");
    keys(&mut a, &[key(KeyCode::Enter), key(KeyCode::Enter)]);
    assert!(!a.switches.mouse, "the first switch (the mouse) went off");
    let Some(Window::List(picker)) = &a.window else { panic!("still open for the next switch") };
    assert_eq!(picker.chosen().map(|row| row.detail), Some("Off".to_string()));
}

/// Alvan, 2026-12-10: "I can't even hold and drag over text to select it".
/// With the mouse taken for clicks, the terminal's own selection is gone,
/// so the app selects: a drag never clicks what it started on, and letting
/// go hands the text to the clipboard.
#[test]
fn a_drag_selects_text_and_does_not_click_what_it_started_on() {
    let mut a = app();
    with_a_long_thought(&mut a, 3);
    let step = place_of(&mut a, Target::Step(0, 0));
    drag(&mut a, (step.x + 4, step.y), (step.x + 30, step.y));
    assert!(!a.turns[0].steps[0].open, "the step under the drag was not opened");
    let selection = a.selection.expect("the drag left a selection for the next frame to copy");
    assert!(!selection.held());
    a.copy_selected("Thought".to_string());
    assert_eq!(a.notice(), Some("Copied 7 characters."));

    // The same press let go in place is still a click.
    a.selection = None;
    press(&mut a, step.x + 4, step.y);
    assert!(a.turns[0].steps[0].open && a.selection.is_none());
}

/// The review, 2026-12-10: Esc in a turn's first moments found nothing to
/// stop (the engine did not know the turn yet); the screen said "Stopping…"
/// and the turn ran on. The stop is kept and asked for again each frame.
#[test]
fn stop_is_remembered_until_the_turn_has_ended() {
    let mut a = app();
    with_a_long_thought(&mut a, 3);
    keys(&mut a, &[key(KeyCode::Esc)]);
    assert_eq!(a.stopping.as_deref(), Some("t1"));
    a.pump();
    assert_eq!(a.stopping, None, "with no engine to ask (this test has none) it is let go of");
}

#[test]
fn a_click_on_commands_with_a_message_in_the_box_opens_them_as_a_window() {
    let mut a = app();
    with_a_finished_turn(&mut a);
    type_text(&mut a, "half a message");
    a.click(Target::Slash);
    assert!(matches!(&a.window, Some(Window::List(p)) if p.kind == Kind::Commands));
    assert_eq!(a.composer.text(), "half a message", "the message is not touched");
    // Typing narrows it; Enter runs the command and the message is still there.
    type_text(&mut a, "help");
    keys(&mut a, &[key(KeyCode::Enter)]);
    assert!(matches!(&a.window, Some(Window::Reader { step: None, .. })), "the help page");
    assert_eq!(a.composer.text(), "half a message");
}

/// A path starts with a slash too: it is a message.
#[test]
fn a_path_is_sent_as_a_message_and_an_unknown_command_is_named() {
    let mut a = app();
    type_text(&mut a, "/usr/bin/foo");
    keys(&mut a, &[key(KeyCode::Enter)]);
    assert_eq!(sent(&a).as_deref(), Some("/usr/bin/foo"));

    let mut a = app();
    type_text(&mut a, "/zz");
    keys(&mut a, &[key(KeyCode::Enter)]);
    assert!(sent(&a).is_none() && a.notice().is_some_and(|said| said.starts_with("There is no command /zz")));
    assert_eq!(a.composer.text(), "/zz", "left for the user to correct");
}

#[test]
fn a_click_in_the_box_moves_the_cursor_there() {
    let mut a = app();
    with_a_finished_turn(&mut a);
    type_text(&mut a, "hello world");
    let l = chat::layout(BIG, &mut a, None);
    press(&mut a, l.input.text.x + 5, l.input.text.y);
    type_text(&mut a, ",");
    assert_eq!(a.composer.text(), "hello, world");
}

#[test]
fn an_opened_chat_is_shown_on_its_own_mode_and_a_new_chat_goes_back_to_the_start() {
    let mut a = app();
    a.picked_model = Some("codex:sol".into());
    let mut turn = Turn::new("saved-0", "earlier question", 0);
    turn.end(TurnState::Done);
    a.show_chat(Opened {
        thread_id: "th-1".into(),
        title: "Old layout tests".into(),
        mode: Some(crate::agent_runtime::ipc::AgentExecutionMode::Plan),
        model: None,
        turns: vec![turn],
        checklist: serde_json::json!([{"content":"One","status":"pending"}]),
    });
    assert_eq!((a.screen, a.mode, a.turns.len(), a.title()), (Screen::Chat, Mode::Plan, 1, Some("Old layout tests")));
    assert_eq!(a.checklist.items.len(), 1, "its checklist came with it");
    assert_eq!(a.picked_model, None, "a pick made for another chat does not follow into this one");
    type_text(&mut a, "/new");
    keys(&mut a, &[key(KeyCode::Enter)]);
    assert_eq!((a.screen, a.mode, a.turns.len(), a.title()), (Screen::Home, Mode::Agent, 0, None));
    assert!(a.checklist.items.is_empty());
}

#[test]
fn a_new_chat_or_another_chat_waits_for_the_running_turn() {
    let mut a = app();
    a.turns.push(Turn::new("t1", "long job", 0));
    a.set_chat_for_tests("th-1", "This one");
    a.screen = Screen::Chat;
    type_text(&mut a, "/new");
    keys(&mut a, &[key(KeyCode::Enter)]);
    assert_eq!((a.screen, a.turns.len()), (Screen::Chat, 1));
    assert!(a.notice().unwrap().contains("still working"));
    let mut list = Picker::new(Kind::Chats, "Chats in this project", "");
    list.show(vec![Section { head: None, rows: vec![
        Row { id: "th-1".into(), title: "This one".into(), detail: "now".into(), current: true },
        Row { id: "th-2".into(), title: "Another".into(), detail: "2h".into(), current: false },
    ] }]);
    a.window = Some(Window::List(list));
    keys(&mut a, &[key(KeyCode::Down), key(KeyCode::Enter)]);
    assert!(a.window.is_some(), "the list stays open with the reason said");
    assert_eq!(a.thread_id.as_deref(), Some("th-1"));
}
