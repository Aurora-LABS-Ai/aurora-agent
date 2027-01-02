//! The window's keys, pressed in a headless window over the made-up chats:
//! Ctrl+K, Ctrl+N, Ctrl+T and Escape.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use aurora_chat_model::{Prompt, PromptEvent, Question, QuestionOption};
use aurora_chat_surface::Surface;
use aurora_transcript::PromptAnswer;
use gpui_kit::component::Root;
use gpui_kit::{px, size, AppContext as _, Entity, TestAppContext, VisualTestContext};

use crate::{command, options::Options, pick::to_send, shell::Shell};

fn open(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        command::bind_keys(cx);
        aurora_editor::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
    });
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let options = Options {
            sample: true,
            ..Options::default()
        };
        let shell = cx.new(|cx| Shell::new(options, Instant::now(), window, cx));
        made = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.run_until_parked();
    (made.expect("made"), cx)
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

/// Put the keyboard in the message box, as a click there does.
fn focus_box(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let composer = shell.read_with(cx, |shell, _| shell.composer.clone());
    cx.update(|window, cx| composer.update(cx, |composer, cx| composer.focus(window, cx)));
    cx.run_until_parked();
}

/// A tool waiting for yes or no in the open chat; what the bar answers.
fn ask(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Arc<Mutex<Vec<String>>> {
    let answers = Arc::new(Mutex::new(Vec::new()));
    let (dock, chat) = shell.read_with(cx, |shell, _| {
        (shell.prompts.clone(), shell.selected.clone().expect("a chat"))
    });
    let heard = answers.clone();
    cx.update(|_, cx| {
        cx.subscribe(&dock, move |_, answer: &PromptAnswer, _| {
            let said = match answer {
                PromptAnswer::Reject { .. } => "refused",
                PromptAnswer::Approve { .. } | PromptAnswer::AlwaysApprove { .. } => "allowed",
                PromptAnswer::Questions { .. } => "answered",
            };
            heard.lock().expect("answers").push(said.to_string());
        })
        .detach();
        dock.update(cx, |dock, cx| {
            dock.apply(
                &PromptEvent::Open {
                    chat_id: chat,
                    prompt: Prompt::Approval {
                        turn_id: "turn".into(),
                        tool_use_id: "call".into(),
                        tool: "Delete".into(),
                        summary: "notes.txt".into(),
                        input: "{}".into(),
                    },
                },
                cx,
            )
        });
    });
    cx.run_until_parked();
    answers
}

/// Typed in the box and picked with Enter, as a person does. The box calls the
/// window while it is being updated: reading it there closed the program.
#[gpui_kit::test]
fn compact_typed_in_the_box_does_not_close_the_program(cx: &mut TestAppContext) {
    run_command(cx, "/compact");
}

#[gpui_kit::test]
fn suggest_typed_in_the_box_does_not_close_the_program(cx: &mut TestAppContext) {
    run_command(cx, "/suggest");
}

fn run_command(cx: &mut TestAppContext, command: &str) {
    let (shell, cx) = open(cx);
    shell.update(cx, |shell, cx| {
        shell.join_commands(Arc::new(aurora_host::FakeHost::new()), cx)
    });
    focus_box(&shell, cx);
    cx.simulate_input(command);
    cx.run_until_parked();
    keys(cx, "enter");
    // The command ran (the typed words are gone) and the window is still here.
    let composer = shell.read_with(cx, |shell, _| shell.composer.clone());
    assert_eq!(composer.read_with(cx, |composer, cx| composer.text(cx)), "");
    assert!(shell.read_with(cx, |shell, _| shell.selected.is_some()));
}

/// A file link in a reply is followed while the reply's view is being updated.
#[gpui_kit::test]
fn a_link_followed_from_the_transcript_opens_the_panel(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    let transcript = shell.read_with(cx, |shell, _| shell.transcript.clone());
    let project = std::env::temp_dir().join(format!("aurora-window-link-{}", std::process::id()));
    std::fs::create_dir_all(&project).expect("folder");
    std::fs::write(project.join("notes.txt"), "made up").expect("file");
    cx.update(|window, cx| {
        aurora_ui::set_link_project(cx, Some(project.clone()));
        transcript.update(cx, |_, cx| aurora_ui::open_link("notes.txt", window, cx));
    });
    cx.run_until_parked();
    assert!(shell.read_with(cx, |shell, cx| {
        shell.dock.as_ref().is_some_and(|dock| dock.read(cx).is_open())
    }));
}

#[gpui_kit::test]
fn a_click_elsewhere_saves_a_rename_and_escape_does_not(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    let id = shell.read_with(cx, |shell, _| shell.selected.clone().expect("a chat"));
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.start_rename(id, "Old name".into(), window, cx)
        })
    });
    cx.run_until_parked();
    assert!(shell.read_with(cx, |shell, _| shell.renaming.is_some()));
    cx.simulate_click(gpui_kit::point(px(800.), px(300.)), gpui_kit::Modifiers::none());
    cx.run_until_parked();
    assert!(shell.read_with(cx, |shell, _| shell.renaming.is_none()));
    assert_eq!(shell.read_with(cx, |shell, _| shell.rename_saves.clone()), [true], "saved");
    // Escape is the one way out that does not save.
    let id = shell.read_with(cx, |shell, _| shell.selected.clone().expect("a chat"));
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.start_rename(id, "Old name".into(), window, cx))
    });
    cx.run_until_parked();
    keys(cx, "escape");
    assert!(shell.read_with(cx, |shell, _| shell.renaming.is_none()));
    assert_eq!(shell.read_with(cx, |shell, _| shell.rename_saves.clone()), [true, false]);
}

/// Today's icon rail cells and chat rows are buttons: Tab reaches them and
/// Enter presses the one it is on.
#[gpui_kit::test]
fn tab_reaches_the_icon_rail_and_the_chat_rows(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    let first = shell.read_with(cx, |shell, _| shell.selected.clone().expect("a chat"));
    let (mut settings, mut another) = (false, false);
    // Each stop in turn: from the window itself, `stop` presses of Tab.
    for stop in 1..40 {
        // What an earlier press did is undone: the list open, every project
        // unfolded.
        shell.update(cx, |shell, cx| {
            if !shell.chats_open {
                shell.toggle_chats(cx);
            }
            shell.fold_all(true, cx);
        });
        cx.run_until_parked();
        let focus = shell.read_with(cx, |shell, _| shell.focus.clone());
        cx.update(|window, cx| focus.focus(window, cx));
        for _ in 0..stop {
            keys(cx, "tab");
        }
        // A keyboard press is the key going down and then up.
        keys(cx, "enter");
        cx.simulate_event(gpui_kit::KeyUpEvent {
            keystroke: gpui_kit::Keystroke::parse("enter").expect("a key"),
        });
        cx.run_until_parked();
        let (page, selected) = shell.read_with(cx, |shell, _| (shell.page, shell.selected.clone()));
        settings |= page == crate::pages::Page::Settings;
        another |= selected.is_some_and(|chat| chat != first);
        if settings && another {
            return;
        }
        shell.update(cx, |shell, cx| shell.show_page(crate::pages::Page::Home, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
    }
    panic!("Tab reached settings: {settings}, a chat row: {another}");
}

/// A long question card scrolls in its own room: the message box stays whole
/// on the window, however small and with the side panel open.
#[gpui_kit::test]
fn a_long_question_leaves_the_message_box_reachable(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.toggle_panel(window, cx)));
    let (dock, chat) = shell.read_with(cx, |shell, _| {
        (shell.prompts.clone(), shell.selected.clone().expect("a chat"))
    });
    let long = "a long made-up choice that goes on for a while ".repeat(4);
    let questions = (0..4)
        .map(|q| Question {
            id: format!("q{q}"),
            prompt: long.clone(),
            options: (0..12)
                .map(|o| QuestionOption { id: format!("o{o}"), label: long.clone() })
                .collect(),
            allow_multiple: true,
        })
        .collect();
    cx.update(|_, cx| {
        dock.update(cx, |dock, cx| {
            dock.apply(
                &PromptEvent::Open {
                    chat_id: chat,
                    prompt: Prompt::Questions {
                        turn_id: "turn".into(),
                        tool_use_id: "call".into(),
                        title: "Made-up questions".into(),
                        questions,
                    },
                },
                cx,
            )
        });
    });
    for (width, height) in [(1378., 889.), (760., 480.)] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        let box_at = cx.debug_bounds("message-box").expect("the message box");
        assert!(box_at.bottom() <= px(height), "{width}x{height}: the box ends at {:?}", box_at.bottom());
        assert!(box_at.top() >= px(0.), "{width}x{height}");
    }
}

/// Aurora Chat can be shown before the engine is up. Joining the box then must
/// leave it on Aurora Chat: Agent / Plan does not exist there.
#[gpui_kit::test]
fn the_engine_coming_up_leaves_aurora_chat_its_own_box(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    let host: Arc<dyn aurora_host::Host> = Arc::new(aurora_host::FakeHost::new());
    for (chat, plan_can_change) in [(true, false), (false, true)] {
        let surface = if chat { Surface::Chat } else { Surface::Build };
        shell.update(cx, |shell, cx| {
            shell.switch_surface(surface, cx);
            shell.join_box(host.clone(), cx);
            // The model button, handed over on the next draw as at a start.
            let models = aurora_models::Models::new(host.clone());
            shell.picker_to_join = Some((models, host.clone()));
            cx.notify();
        });
        cx.run_until_parked();
        let composer = shell.read_with(cx, |shell, _| shell.composer.clone());
        let changed = composer.update(cx, |composer, cx| composer.toggle_plan(cx));
        assert_eq!(changed, plan_can_change, "Aurora Chat: {chat}");
    }
}

/// The side panel ends where the window does: nothing of it is pushed off the
/// right edge.
#[gpui_kit::test]
fn the_side_panel_stays_inside_the_window(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.toggle_panel(window, cx)));
    for (width, height) in [(1268., 794.), (760., 480.), (1920., 1080.)] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        let head = cx.debug_bounds("dock-head").expect("the panel's head");
        let edge = cx.debug_bounds("resize-edge").expect("its edge");
        println!("{width}: edge {:?} head {:?}", edge, head);
        assert!(head.right() <= px(width), "{width}: the panel ends at {:?}", head.right());
    }
}

/// The line people see beside the chat list and the side panel is the chat
/// card's border: taking hold of it sizes them, and nothing jumps.
#[gpui_kit::test]
fn the_line_beside_a_panel_can_be_dragged(cx: &mut TestAppContext) {
    let (_shell, cx) = {
        let (shell, cx) = open(cx);
        cx.update(|window, cx| shell.update(cx, |shell, cx| shell.toggle_panel(window, cx)));
        cx.simulate_resize(size(px(1920.), px(1080.)));
        cx.run_until_parked();
        (shell, cx)
    };
    let near = px(4.);
    let half = aurora_theme::stroke::HAIRLINE / 2.;
    let card = |cx: &mut VisualTestContext| cx.debug_bounds("conversation-card").expect("the chat");
    let drag = |cx: &mut VisualTestContext, from: gpui_kit::Point<gpui_kit::Pixels>, by: f32| {
        let (button, none) = (gpui_kit::MouseButton::Left, gpui_kit::Modifiers::default());
        cx.simulate_mouse_move(from, None, none);
        cx.simulate_mouse_down(from, button, none);
        for part in [by.signum() * 3., by / 2., by] {
            cx.simulate_mouse_move(from + gpui_kit::point(px(part), px(0.)), button, none);
        }
        cx.simulate_mouse_up(from + gpui_kit::point(px(by), px(0.)), button, none);
        cx.run_until_parked();
    };

    let before = card(cx);
    let panel = cx.debug_bounds("dock-head").expect("the panel's head").left();
    drag(cx, gpui_kit::point(before.right() - half, before.center().y), -100.);
    let moved = panel - cx.debug_bounds("dock-head").expect("the panel's head").left();
    assert!((moved - px(100.)).abs() <= near, "the panel went {moved:?} for 100");

    let before = card(cx);
    drag(cx, gpui_kit::point(before.left() + half, before.center().y), -40.);
    let moved = before.left() - card(cx).left();
    assert!((moved - px(40.)).abs() <= near, "the chat list went {moved:?} for 40");
}

#[gpui_kit::test]
fn at_the_narrowest_width_with_the_side_panel_the_chat_list_stays(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.toggle_panel(window, cx)));
    cx.simulate_resize(size(px(760.), px(480.)));
    cx.run_until_parked();
    assert!(shell.read_with(cx, |shell, _| shell.chats_open));
    shell.update(cx, |shell, cx| shell.toggle_chats(cx));
    cx.run_until_parked();
    let button = cx.debug_bounds("open-rail").expect("the button, panel open");
    assert!(button.right() <= px(760.));
    cx.simulate_click(button.center(), gpui_kit::Modifiers::none());
    cx.run_until_parked();
    assert!(shell.read_with(cx, |shell, _| shell.chats_open));
}

#[gpui_kit::test]
fn a_folded_chat_list_has_a_button_that_brings_it_back(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    assert!(cx.debug_bounds("open-rail").is_none(), "nothing to open");
    shell.update(cx, |shell, cx| shell.toggle_chats(cx));
    cx.run_until_parked();
    // At the narrowest window too.
    for (width, height) in [(1280., 800.), (760., 480.)] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        let button = cx.debug_bounds("open-rail").expect("the button");
        assert!(button.right() <= px(width) && button.bottom() <= px(height));
    }
    let button = cx.debug_bounds("open-rail").expect("the button");
    cx.simulate_click(button.center(), gpui_kit::Modifiers::none());
    cx.run_until_parked();
    assert!(shell.read_with(cx, |shell, _| shell.chats_open));
}

#[gpui_kit::test]
fn ctrl_k_opens_the_command_center_and_escape_closes_it(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    keys(cx, "ctrl-k");
    assert!(shell.read_with(cx, |s, _| s.palette.is_some()));
    keys(cx, "escape");
    assert!(shell.read_with(cx, |s, _| s.palette.is_none()));
    // And from inside the message box.
    focus_box(&shell, cx);
    keys(cx, "ctrl-k");
    assert!(shell.read_with(cx, |s, _| s.palette.is_some()), "the box does not eat it");
    keys(cx, "ctrl-k");
    assert!(shell.read_with(cx, |s, _| s.palette.is_none()), "pressed again it closes");
}

#[gpui_kit::test]
fn ctrl_n_goes_to_a_new_chat_at_home(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    assert!(shell.read_with(cx, |s, _| !s.at_home()));
    focus_box(&shell, cx);
    keys(cx, "ctrl-n");
    assert!(shell.read_with(cx, |s, _| s.at_home()));
    assert!(to_send(String::new()).is_none(), "and nothing was sent by it");
}

/// The header's pencil: a new chat in the same project, ready to be typed in,
/// and no button over a chat that is already new.
#[gpui_kit::test]
fn the_headers_pencil_starts_a_new_chat_in_the_same_project(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    let before = shell.read_with(cx, |s, _| (s.project_root(), s.selected.clone()));
    let pencil = cx.debug_bounds("header-new-chat").expect("the pencil").center();
    cx.simulate_click(pencil, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    let after = shell.read_with(cx, |s, _| (s.project_root(), s.selected.clone()));
    assert!(shell.read_with(cx, |s, _| s.at_home()));
    assert_eq!(after.0, before.0, "the same project");
    assert_ne!(after.1, before.1, "another chat");
    assert!(cx.debug_bounds("header-new-chat").is_none(), "nothing to do here");
    cx.simulate_input("hello");
    let typed = shell.read_with(cx, |s, cx| s.composer.read(cx).text(cx).to_string());
    assert_eq!(typed, "hello");
}

#[gpui_kit::test]
fn ctrl_t_opens_a_new_tab_in_the_side_panel(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    keys(cx, "ctrl-t");
    let tabs = shell.read_with(cx, |shell, cx| {
        let dock = shell.dock.as_ref().expect("the panel").read(cx);
        (dock.is_open(), dock.tabs().count())
    });
    assert_eq!(tabs, (true, 1));
}

#[gpui_kit::test]
fn escape_in_the_message_box_refuses_what_is_waiting(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    focus_box(&shell, cx);
    let answers = ask(&shell, cx);
    focus_box(&shell, cx);
    keys(cx, "escape");
    assert_eq!(*answers.lock().expect("answers"), ["refused"]);
    keys(cx, "escape");
    assert_eq!(answers.lock().expect("answers").len(), 1, "one refusal, not two");
}

#[gpui_kit::test]
fn escape_closes_what_is_on_top_before_it_refuses(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    let answers = ask(&shell, cx);
    keys(cx, "ctrl-k");
    keys(cx, "escape");
    assert!(shell.read_with(cx, |s, _| s.palette.is_none()));
    assert!(answers.lock().expect("answers").is_empty(), "the approval still waits");
    keys(cx, "escape");
    assert_eq!(*answers.lock().expect("answers"), ["refused"]);
}

/// A turn that ends is told by a chip, at home and in a chat; it opens the
/// chat it names and goes by itself.
#[gpui_kit::test]
fn a_chip_tells_which_chat_ended_and_opens_it(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    let (here, other) = shell.read_with(cx, |shell, _| {
        let chats = &shell.rail.groups[0].chats;
        let here = shell.selected.clone().expect("a chat");
        let other = chats.iter().find(|c| c.id != here).expect("another").id.clone();
        (here, other)
    });
    let ended = |cx: &mut VisualTestContext, chat: &str| {
        shell.update(cx, |shell, cx| shell.note_ended(chat, false, cx));
        cx.run_until_parked();
    };
    ended(cx, &other);
    let chip = cx.debug_bounds("chat-ended").expect("the chip");
    cx.simulate_click(chip.center(), gpui_kit::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(shell.read_with(cx, |s, _| s.selected.clone()), Some(other));
    assert!(cx.debug_bounds("chat-ended").is_none(), "gone once it was used");

    ended(cx, &here);
    // At the narrowest window too it stays inside.
    cx.simulate_resize(size(px(760.), px(480.)));
    cx.run_until_parked();
    let chip = cx.debug_bounds("chat-ended").expect("the chip");
    assert!(chip.right() <= px(760.), "{chip:?}");
    cx.executor().advance_clock(std::time::Duration::from_secs(6));
    cx.run_until_parked();
    assert!(cx.debug_bounds("chat-ended").is_none(), "it goes by itself");
}

/// The list's own filter had the keyboard; however the list goes, the next
/// key must reach the window, or the box that was pressed.
#[gpui_kit::test]
fn keys_still_work_after_the_project_list_closes(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    keys(cx, "ctrl-n");
    let press = |cx: &mut VisualTestContext, on: &'static str| {
        let at = cx.debug_bounds(on).expect(on).center();
        cx.simulate_click(at, gpui_kit::Modifiers::none());
        cx.run_until_parked();
    };
    let listed = |cx: &mut VisualTestContext| shell.read_with(cx, |s, _| s.home.menu.is_some());
    for leave in ["escape", "the button"] {
        press(cx, "project-switcher");
        assert!(listed(cx), "{leave}: open");
        match leave {
            "escape" => keys(cx, "escape"),
            _ => press(cx, "project-switcher"),
        }
        assert!(!listed(cx), "{leave}: closed");
        keys(cx, "ctrl-k");
        assert!(shell.read_with(cx, |s, _| s.palette.is_some()), "{leave}: Ctrl+K is heard");
        keys(cx, "escape");
    }
}

#[gpui_kit::test]
fn a_rename_is_left_by_escape_the_search_box_and_another_chat(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    let (first, other) = shell.read_with(cx, |shell, _| {
        let chats = &shell.rail.groups[0].chats;
        (chats[0].id.clone(), chats[1].id.clone())
    });
    let rename = |cx: &mut VisualTestContext| {
        let (shell, id) = (shell.clone(), first.clone());
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.start_rename(id, "a name".into(), window, cx)
            })
        });
        cx.run_until_parked();
    };
    let renaming = |cx: &mut VisualTestContext| shell.read_with(cx, |s, _| s.renaming.is_some());

    rename(cx);
    assert!(renaming(cx));
    keys(cx, "escape");
    assert!(!renaming(cx), "Escape leaves it");

    rename(cx);
    let search = shell.read_with(cx, |shell, _| shell.search.clone());
    cx.update(|window, cx| {
        let handle = gpui_kit::Focusable::focus_handle(search.read(cx), cx);
        window.focus(&handle, cx);
    });
    cx.run_until_parked();
    cx.simulate_input("a");
    cx.run_until_parked();
    assert!(!renaming(cx), "typing in the search box leaves it");
    search.update_in(cx, |search, window, cx| search.set_value("", window, cx));
    cx.run_until_parked();

    rename(cx);
    shell.update(cx, |shell, cx| shell.open_chat(&other, cx));
    cx.run_until_parked();
    assert!(!renaming(cx), "opening another chat leaves it");
}

#[gpui_kit::test]
fn escape_clears_the_chat_search(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    let search = shell.read_with(cx, |shell, _| shell.search.clone());
    cx.update(|window, cx| {
        let handle = gpui_kit::Focusable::focus_handle(search.read(cx), cx);
        window.focus(&handle, cx);
    });
    cx.run_until_parked();
    cx.simulate_input("export");
    cx.run_until_parked();
    assert_eq!(search.read_with(cx, |s, _| s.value().to_string()), "export");
    keys(cx, "escape");
    assert_eq!(search.read_with(cx, |s, _| s.value().to_string()), "");
}
