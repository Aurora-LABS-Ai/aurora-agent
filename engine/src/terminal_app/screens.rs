//! Whole screens, drawn into a buffer the way the loop draws them, and read
//! back as text: what is on which line at 120 × 34 and at 80 × 24.
//!
//! The parts have their own tests; these catch what only shows when they are
//! drawn together (a window over the chat, a tall message box pushing the
//! chat up, the checklist over the first lines).
//!
//! To look at the screens: `AURORA_SHOW_SCREENS=1 cargo test --lib
//! terminal_app::screens -- --nocapture --test-threads=1`.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use ratatui::Terminal;

use super::app::{App, Placed, Screen, Window};
use super::picker::{Kind, Picker, Row, Section};
use super::target::Target;
use super::transcript::{Turn, TurnState};
use super::{chat, draw_window, home, window_layout};

const BIG: Rect = Rect::new(0, 0, 120, 34);
const SMALL: Rect = Rect::new(0, 0, 80, 24);

/// One frame as the loop draws it, as lines of text, and where the cursor is.
fn draw(area: Rect, app: &mut App) -> (Vec<String>, (u16, u16)) {
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).expect("test terminal");
    let window = window_layout(app, area);
    match app.screen {
        Screen::Home => {
            let layout = home::layout(area, app.data.starters.len(), &app.composer);
            let extras = home::extras(&layout, app, area);
            terminal
                .draw(|frame| {
                    home::draw(frame, app, &layout, &extras);
                    draw_window(frame, app, window.as_ref());
                })
                .expect("draw");
        }
        Screen::Chat => {
            let layout = chat::layout(area, app, None);
            terminal
                .draw(|frame| {
                    chat::draw(frame, app, &layout);
                    draw_window(frame, app, window.as_ref());
                })
                .expect("draw");
        }
    }
    let cursor = terminal.get_cursor_position().expect("cursor");
    let buffer = terminal.backend().buffer();
    let lines: Vec<String> = (0..area.height)
        .map(|y| (0..area.width).map(|x| buffer[(x, y)].symbol()).collect::<String>().trim_end().to_string())
        .collect();
    if std::env::var_os("AURORA_SHOW_SCREENS").is_some() {
        println!("┌{}┐", "─".repeat(area.width as usize));
        for line in &lines {
            println!("│{line}");
        }
        println!("└{}┘ cursor {:?}", "─".repeat(area.width as usize), cursor);
    }
    (lines, (cursor.x, cursor.y))
}

fn find(lines: &[String], needle: &str) -> usize {
    lines.iter().position(|line| line.contains(needle)).unwrap_or_else(|| panic!("{needle:?} is not on screen:\n{}", lines.join("\n")))
}

fn type_into(app: &mut App, text: &str) {
    for c in text.chars() {
        let key = if c == '\n' { KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT) } else { KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE) };
        match app.screen {
            Screen::Home => {
                let layout = home::layout(BIG, app.data.starters.len(), &app.composer);
                let extras = home::extras(&layout, app, BIG);
                app.on_key(key, &Placed::Home(&layout, &extras), None);
            }
            Screen::Chat => {
                let layout = chat::layout(BIG, app, None);
                app.on_key(key, &Placed::Chat(&layout), None);
            }
        }
    }
}

/// A chat with one finished turn (a thought, a note, a read, an edit, a
/// failed command, an answer with Markdown) and its usage.
fn a_chat(app: &mut App) {
    let mut turn = Turn::new("t1", "fix the two failing wordmark tests", 0);
    for event in [
        serde_json::json!({"type":"stream_attempt_started"}),
        serde_json::json!({"type":"thinking","text":"The tests compare by address.\nA const is copied at each use."}),
        serde_json::json!({"type":"text_delta","delta":"Checking the file first."}),
        serde_json::json!({"type":"tool_use","id":"a","name":"file_read","input":{"path":"E:/x/src/wordmark.rs"}}),
        serde_json::json!({"type":"tool_execution_result","id":"a","name":"file_read","input":{},"content":"1 line\n2 line","is_error":false}),
        serde_json::json!({"type":"tool_use","id":"b","name":"file_edit","input":{"path":"E:/x/src/wordmark.rs","old_string":"pub const LARGE","new_string":"pub static LARGE"}}),
        serde_json::json!({"type":"tool_execution_result","id":"b","name":"file_edit","input":{},"content":"ok","is_error":false}),
        serde_json::json!({"type":"tool_use","id":"c","name":"shell_execute","input":{"command":"cargo test --lib wordmark"}}),
        serde_json::json!({"type":"tool_execution_result","id":"c","name":"shell_execute","input":{},"content":"error[E0277]: mismatched","is_error":true}),
        serde_json::json!({"type":"usage","input_tokens":2_400,"output_tokens":600,"cache_read_input_tokens":96_000}),
        serde_json::json!({"type":"text_delta","delta":"**Both tests pass now.** The patterns were `const`:\n- each use made a copy\n- so the address differed"}),
    ] {
        turn.apply(&event);
    }
    turn.end(TurnState::Done);
    app.turns.push(turn);
    app.screen = Screen::Chat;
    app.set_chat_for_tests("th-2", "Wordmark patterns compared by address");
}

fn a_checklist(app: &mut App) {
    app.checklist.set(&serde_json::json!([
        {"content":"Make the patterns comparable","status":"completed"},
        {"content":"Fix both layout tests","status":"completed"},
        {"content":"Run the terminal tests","activeForm":"Running the terminal tests","status":"in_progress"},
        {"content":"Run the app's tests","status":"pending"},
        {"content":"Write the summary","status":"pending"},
    ]));
}

#[test]
fn the_start_screen_names_the_project_and_the_two_ways_in() {
    let mut app = App::for_tests();
    for area in [BIG, SMALL] {
        let (lines, cursor) = draw(area, &mut app);
        let input = find(&lines, "Message Aurora");
        assert!(lines[input].contains("/ for commands"));
        assert_eq!(cursor.1 as usize, input, "the cursor is in the box");
        let meta = find(&lines, "DeepSeek V4.1 Flash · High");
        assert!(lines[meta].contains("Agent") && lines[meta].contains("Enter  send"));
        let foot = lines.last().expect("the bottom line");
        assert!(foot.starts_with(" E:\\VOID-EDITOR\\Aurora-Agent-IDE"), "the project is named: {foot:?}");
        assert!(foot.ends_with("/ commands   ? help"), "{foot:?}");
    }
}

#[test]
fn a_message_of_several_lines_grows_the_box_and_keeps_the_cursor_on_its_last_line() {
    let mut app = App::for_tests();
    type_into(&mut app, "first line\nsecond line\nthird");
    let (lines, cursor) = draw(BIG, &mut app);
    let first = find(&lines, "first line");
    assert!(lines[first + 1].contains("second line") && lines[first + 2].contains("third"));
    assert_eq!(cursor.1 as usize, first + 2);
    assert_eq!(cursor.0 as usize, lines[first + 2].find("third").expect("drawn") + "third".len() - "│ ".len() + 2);
    let meta = find(&lines, "Enter  send");
    assert!(meta > first + 2, "the model line stays under the text");
    assert!(find(&lines, "Row 0") > meta, "the starter rows moved down, not under the box");
}

#[test]
fn typing_a_slash_lists_the_commands_against_the_box_on_both_screens() {
    // The start screen: under the box, over the starter rows.
    let mut app = App::for_tests();
    type_into(&mut app, "/");
    let (lines, _) = draw(BIG, &mut app);
    let meta = find(&lines, "Enter  send");
    let first = find(&lines, "/chats");
    assert_eq!(first, meta + 2, "right under the box");
    assert!(lines[first].contains("Open another chat of this project"));
    assert!(lines[find(&lines, "/quit")].contains("Leave Aurora"));
    // The chat: above the box, which sits at the bottom.
    let mut app = App::for_tests();
    a_chat(&mut app);
    type_into(&mut app, "/mo");
    for area in [BIG, SMALL] {
        let (lines, _) = draw(area, &mut app);
        let model = find(&lines, "/model");
        assert!(lines[model + 1].contains("/mode") && lines[model + 2].contains('╭'), "the two matches, then the box:\n{}", lines.join("\n"));
        assert!(!lines.iter().any(|line| line.contains("/chats")), "only what matches is listed");
    }
}

#[test]
fn a_chat_draws_its_name_its_card_its_answer_and_how_full_it_is() {
    let mut app = App::for_tests();
    a_chat(&mut app);
    for area in [BIG, SMALL] {
        let (lines, _) = draw(area, &mut app);
        assert!(lines[0].contains("Wordmark patterns compared by address"), "the chat's name on the top line: {:?}", lines[0]);
        let user = find(&lines, "› fix the two failing wordmark tests");
        let card = find(&lines, "Worked");
        assert!(card > user && lines[card].contains("4 steps"), "{:?}", lines[card]);
        assert!(lines[find(&lines, "Edit")].contains("wordmark.rs") && lines[find(&lines, "Edit")].contains("+1 −1"));
        assert!(lines[find(&lines, "cargo test --lib wordmark")].contains("failed"));
        let answer = find(&lines, "Both tests pass now.");
        assert!(!lines[answer].contains("**"), "Markdown marks are drawn, not shown");
        assert!(lines[answer + 1].contains("• each use made a copy"));
        let status = lines.last().expect("the status line");
        assert!(status.starts_with(" Context 37% · 99k of 262k"), "{status:?}");
        assert!(status.ends_with("/ commands   ? help"), "{status:?}");
    }
    // Seen in Alvan's build (2026-12-10): "0s" down every row of the card.
    // A step that took under a second shows no clock; a longer one does.
    let (lines, _) = draw(BIG, &mut app);
    let run = find(&lines, "cargo test --lib wordmark");
    assert!(!lines[run].contains("0s"), "{:?}", lines[run]);
    app.turns[0].steps.last_mut().expect("the run").took = Some(std::time::Duration::from_secs(72));
    let (lines, _) = draw(BIG, &mut app);
    assert!(lines[run].contains("1m 12s · failed"), "{:?}", lines[run]);
}

/// Alvan's recording and words, 2026-12-10: reads with no file name, a read
/// "running" for two minutes behind a command, no way to send that command
/// to the background, and chapters shown as a step ("make it show headings").
#[test]
fn a_running_card_names_its_reads_shows_chapters_as_headings_and_offers_the_background() {
    let mut app = App::for_tests();
    let mut turn = Turn::new("t1", "understand the project", 0);
    for event in [
        serde_json::json!({"type":"tool_use","id":"c1","name":"chapter","input":{"title":"Map the project"}}),
        serde_json::json!({"type":"tool_use","id":"r1","name":"file_read","input":{"path":["src/server/mail/send.ts","src/server/mail/queue.ts"]}}),
        serde_json::json!({"type":"tool_execution_result","id":"r1","name":"file_read","input":{},"is_error":false,
            "content":"{\"files\":[{\"path\":\"a\",\"success\":true,\"lines\":120},{\"path\":\"b\",\"success\":true,\"lines\":64}]}"}),
        serde_json::json!({"type":"tool_use","id":"c2","name":"chapter","input":{"title":"Run the project's own checks"}}),
        serde_json::json!({"type":"tool_use","id":"run","name":"shell_execute","input":{"command":"pnpm test"}}),
        serde_json::json!({"type":"tool_use","id":"r2","name":"file_read","input":{"path":"vitest.config.ts"}}),
        serde_json::json!({"type":"tool_execution_start","id":"run","name":"shell_execute","input":{}}),
    ] {
        turn.apply(&event);
    }
    // The command (row 3) has run for 12 seconds.
    turn.steps[3].started -= std::time::Duration::from_secs(12);
    app.turns.push(turn);
    app.screen = Screen::Chat;
    let (lines, _) = draw(BIG, &mut app);
    let first = find(&lines, "Map the project");
    assert!(lines[first].contains("├─ ▾ Map the project") && lines[first].trim_end().ends_with('─'), "a heading on the spine with a rule to the edge: {:?}", lines[first]);
    assert!(lines[first + 1].contains("Read") && lines[first + 1].contains("send.ts, queue.ts") && lines[first + 1].contains("184 lines"), "{:?}", lines[first + 1]);
    assert!(lines[find(&lines, "Working")].contains("3 steps"), "headings are not counted as steps");
    let run = find(&lines, "pnpm test");
    assert!(lines[run].contains("12s") && lines[run].contains("Ctrl+B background"), "{:?}", lines[run]);
    assert!(lines[run + 1].contains("vitest.config.ts") && lines[run + 1].contains("waiting") && !lines[run + 1].contains("12s"), "{:?}", lines[run + 1]);

    // A click on a heading folds its rows; the count says what is put away.
    app.click(Target::Step(0, 0));
    let (lines, _) = draw(BIG, &mut app);
    let first = find(&lines, "Map the project");
    assert!(lines[first].contains("▸ Map the project") && lines[first].contains("1 step"), "{:?}", lines[first]);
    assert!(!lines.iter().any(|line| line.contains("send.ts")), "its rows are put away");
    assert!(lines.iter().any(|line| line.contains("pnpm test")), "the next chapter's rows stay");

    // Ctrl+B with no engine in this test: it says so and breaks nothing.
    app.click(Target::Background);
    assert_eq!(app.notice(), Some("Aurora is still starting."));
}

/// Alvan's recording, 2026-12-11, at 2:02: a long turn had pushed the card's
/// title and spinner off the top, the model was writing a long file, and
/// nothing on screen moved: "no way to tell whether he is working or stuck".
/// The running turn stays on screen as a whole: the message, the card's
/// title, and its steps scrolling inside a fixed area, as the app's work
/// card does.
#[test]
fn a_long_running_turn_keeps_its_title_on_screen_and_scrolls_inside_the_card() {
    let mut app = App::for_tests();
    let mut turn = Turn::new("t1", "build the floating indicator", 0);
    for k in 1..=60 {
        turn.apply(&serde_json::json!({"type":"tool_use","id":format!("s{k}"),"name":"grep","input":{"pattern":format!("pattern {k}")}}));
        turn.apply(&serde_json::json!({"type":"tool_execution_result","id":format!("s{k}"),"name":"grep","input":{},"content":"1 match","is_error":false}));
    }
    app.turns.push(turn);
    app.screen = Screen::Chat;
    for area in [BIG, SMALL] {
        let (lines, _) = draw(area, &mut app);
        let message = find(&lines, "› build the floating indicator");
        let title = find(&lines, "Working");
        assert!(message < title && lines[title].contains("60 steps"), "the message and the card's title are both on screen");
        assert!(lines[title + 1].contains("↑") && lines[title + 1].contains("earlier lines"), "{:?}", lines[title + 1]);
        let newest = find(&lines, "Searched pattern 60");
        assert!(lines[newest].contains("╰─"), "the newest step closes the spine");
        assert!(!lines.iter().any(|line| line.contains("pattern 1 ") || line.ends_with("pattern 1")), "the oldest steps are inside the card, out of sight");
    }

    // The wheel over the card scrolls the card, not the chat.
    let layout = chat::layout(BIG, &mut app, None);
    let area = layout.card_area.expect("the card's area");
    assert!(layout.card_max_scroll > 0 && layout.max_scroll == 0, "the turn fits the screen; only the card has more");
    let wheel = crossterm::event::MouseEvent { kind: crossterm::event::MouseEventKind::ScrollUp, column: area.x + 4, row: area.y + 2, modifiers: KeyModifiers::NONE };
    app.on_mouse(wheel, &Placed::Chat(&layout), None);
    let (lines, _) = draw(BIG, &mut app);
    assert!(lines.iter().any(|line| line.contains("↓") && line.contains("newer lines")), "scrolled up inside the card");
    assert!(lines.iter().any(|line| line.contains("Working")), "and its title has not moved");

    // The turn ends: the card folds to its title, as the app's does.
    app.end_turn_for_tests("t1");
    let (lines, _) = draw(BIG, &mut app);
    assert!(lines[find(&lines, "Worked")].contains("▸") && !lines.iter().any(|line| line.contains("Searched pattern")), "folded");
    app.click(Target::Card(0));
    let (lines, _) = draw(BIG, &mut app);
    // Opened, all of it is there, and the title that was clicked stays where
    // it is with the first steps under it.
    assert!(lines.iter().any(|line| line.contains("▾ Worked")) && lines.iter().any(|line| line.ends_with("Searched pattern 1")), "a click opens it again");
}

/// A new chat is named after its first message, which is the next thing on
/// screen: the name is not said twice.
#[test]
fn a_chat_named_after_its_first_message_does_not_repeat_it_on_the_top_line() {
    let mut app = App::for_tests();
    a_chat(&mut app);
    app.set_chat_for_tests("th-2", "Fix the two failing wordmark tests");
    let (lines, _) = draw(BIG, &mut app);
    assert_eq!(lines[0], "", "the top line stays empty");
    assert!(lines[2].contains("› fix the two failing wordmark tests"));
}

#[test]
fn the_checklist_sits_in_the_top_right_corner_and_opens_under_it() {
    let mut app = App::for_tests();
    a_chat(&mut app);
    a_checklist(&mut app);
    for area in [BIG, SMALL] {
        let (lines, _) = draw(area, &mut app);
        assert!(lines[0].ends_with("✓ 2/5 · Running the terminal tests ▾"), "{:?}", lines[0]);
        assert!(lines[0].contains("Wordmark patterns"), "beside the chat's name");
        app.click(Target::Checklist);
        let (lines, _) = draw(area, &mut app);
        assert!(lines[0].ends_with('▴'));
        let head = find(&lines, "Checklist  2 of 5");
        assert_eq!(head, 1, "right under its line");
        assert!(lines[head + 2].contains("✓ Make the patterns comparable"));
        assert!(lines[head + 4].contains("▸ Running the terminal tests"));
        assert!(lines[head + 6].contains("○ Write the summary"));
        app.click(Target::Checklist);
    }
}

#[test]
fn an_opened_thought_shows_its_newest_lines_and_offers_the_rest() {
    let mut app = App::for_tests();
    let mut turn = Turn::new("t1", "think hard", 0);
    let text: Vec<String> = (1..=200).map(|n| format!("thought line {n}")).collect();
    turn.apply(&serde_json::json!({"type":"thinking","text": text.join("\n")}));
    app.turns.push(turn);
    app.screen = Screen::Chat;
    app.click(Target::Step(0, 0));
    for area in [BIG, SMALL] {
        let (lines, _) = draw(area, &mut app);
        let more = find(&lines, "… 192 earlier lines · show all");
        assert!(lines[more + 1].contains("thought line 193") && lines[more + 8].contains("thought line 200"));
        assert!(!lines.iter().any(|line| line.contains("thought line 192")), "only the newest eight are in the chat");
        assert!(find(&lines, "Working") < more, "the card's title is still on screen");
    }
    // "show all": the whole thought in a reader over the chat.
    app.click(Target::ShowAll(0, 0));
    let (lines, _) = draw(BIG, &mut app);
    let title = find(&lines, "Thought");
    assert!(lines[title].contains("esc"));
    assert!(lines.iter().any(|line| line.contains("thought line 200")), "it opens on the newest line");
    assert!(lines[find(&lines, "Esc or a click outside closes")].contains("of 200"));
}

#[test]
fn the_model_list_sits_over_the_chat_with_the_cursor_in_its_search() {
    let mut app = App::for_tests();
    a_chat(&mut app);
    app.click(Target::Model);
    for area in [BIG, SMALL] {
        let (lines, cursor) = draw(area, &mut app);
        let title = find(&lines, "Model for this chat");
        assert!(lines[title].contains("esc"));
        let search = find(&lines, "Type to search");
        assert_eq!((search, cursor.1 as usize), (title + 2, title + 2));
        let this = find(&lines, "This chat");
        assert!(lines[this + 1].contains("● DeepSeek V4.1 Flash") && lines[this + 1].contains("262K  Verda"));
        let used = find(&lines, "Most used");
        assert!(lines[used + 1].contains("GPT-6.1 Sol") && lines[used + 1].contains("Codex"));
        assert!(lines[find(&lines, "All providers")].contains("2 ›"));
        assert!(lines[find(&lines, "Enter choose")].contains("← back"));
    }
}

#[test]
fn the_chat_list_groups_pinned_and_recent_and_cuts_a_long_title() {
    let mut app = App::for_tests();
    a_chat(&mut app);
    let mut list = Picker::new(Kind::Chats, "Chats in this project", "↑↓ move · Enter open · Esc close");
    let row = |id: &str, title: &str, detail: &str, current: bool| Row { id: id.into(), title: title.into(), detail: detail.into(), current };
    list.show(vec![
        Section { head: Some("Pinned".into()), rows: vec![row("th-1", "Make the terminal native", "now", false)] },
        Section {
            head: Some("Recent".into()),
            rows: vec![
                row("th-2", "Fix the two failing wordmark tests", "2h", true),
                row("th-3", "A chat with a title far too long to fit on one line of the list, so it is cut with an ellipsis", "12 Nov", false),
            ],
        },
    ]);
    app.window = Some(Window::List(list));
    for area in [BIG, SMALL] {
        let (lines, _) = draw(area, &mut app);
        let pinned = find(&lines, "Pinned");
        assert!(lines[pinned + 1].contains("Make the terminal native") && lines[pinned + 1].contains("now"));
        let recent = find(&lines, "Recent");
        assert_eq!(recent, pinned + 3, "a gap between the sections");
        assert!(lines[recent + 1].contains("● Fix the two failing wordmark tests") && lines[recent + 1].contains("2h"));
        assert!(lines[recent + 2].contains("…") && lines[recent + 2].contains("12 Nov"), "cut, with the date kept");
        assert!(lines[find(&lines, "Enter open")].contains("Esc close"));
    }
}

#[test]
fn a_waiting_message_shows_above_the_box_and_a_tall_box_leaves_the_chat_room() {
    let mut app = App::for_tests();
    a_chat(&mut app);
    app.turns.push(Turn::new("t2", "now run every test", 0));
    app.set_waiting_for_tests("and tell me\nwhich were slow");
    app.composer.insert("one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten");
    for area in [BIG, SMALL] {
        let (lines, cursor) = draw(area, &mut app);
        let waiting = find(&lines, "Aurora reads this after its current step: and tell me which were slow");
        assert!(lines[waiting + 1].contains('╭'), "right above the box");
        let working = find(&lines, "Working");
        assert!(working < waiting, "the running card is still on screen at {area:?}");
        assert!(lines[find(&lines, "ten")].contains("ten") && cursor.1 as usize == find(&lines, "ten"));
        assert!(lines[find(&lines, "Esc  stop")].contains("Agent"));
    }
}
