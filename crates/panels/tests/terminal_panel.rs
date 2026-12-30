//! The terminal through the dock: an agent's terminal while the panel is
//! hidden, a script from New tab, the exit and error texts, and a view that
//! stays put while output arrives.
use aurora_host::FakeHost;
use aurora_panels::{
    terminal::{screen::Screen, Terminal},
    Dock, Kind, Registry, Surface, Tab,
};
use aurora_theme as theme;
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    size, AppContext as _, ClipboardItem, Entity, Modifiers, MouseButton, TestAppContext,
    VisualTestContext,
};
use serde_json::{json, Value};
use std::sync::Arc;

fn host() -> Arc<FakeHost> {
    let host = Arc::new(FakeHost::new());
    host.answer("shell_profiles_get", json!({"version": 1, "profiles": []}))
        .answer(
            "terminal_pty_open_events",
            json!({"id": 1, "pid": 7, "exe": "C:\\pwsh.exe"}),
        )
        .answer("terminal_pty_attach_events", Value::Null)
        .answer("terminal_pty_resize", Value::Null)
        .answer("terminal_pty_write", Value::Null)
        .answer(
            "project_run_scripts",
            json!([
                {"name": "dev", "command": "pnpm run dev", "source": "package.json"}
            ]),
        );
    host
}

fn setup<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<FakeHost>,
) -> (Entity<Dock>, &'a mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = host.clone();
    let (dock, cx) = cx.add_window_view(move |window, cx| {
        let mut dock = Dock::new(
            host,
            Registry::default().with_terminal(Some("D:\\demo".into())),
            Surface::Build,
            cx,
        );
        dock.watch(window, cx);
        dock
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    (dock, cx)
}

fn called(host: &FakeHost, command: &str) -> usize {
    host.calls().iter().filter(|c| c.command == command).count()
}

#[gpui_kit::test]
fn an_agents_terminal_opens_the_hidden_panel(cx: &mut TestAppContext) {
    let host = host();
    let (dock, cx) = setup(cx, &host);
    host.emit("terminal-opened", json!({"id": 9, "title": "Dev server", "shell": "pwsh", "ownerThread": "t", "command": "pnpm dev"}));
    cx.run_until_parked();
    cx.update(|_, cx| {
        let dock = dock.read(cx);
        assert!(dock.is_open());
        assert_eq!(
            dock.tabs().map(|(_, t)| t.kind).collect::<Vec<_>>(),
            [Kind::Terminal]
        );
        let term = dock.terminal().unwrap();
        assert_eq!(term.read(cx).active_id(), Some(9));
    });
    // No shell of its own beside the agent's.
    assert_eq!(called(&host, "terminal_pty_open_events"), 0);
    assert_eq!(called(&host, "terminal_pty_attach_events"), 1);
}

#[gpui_kit::test]
fn a_script_runs_in_its_own_shell(cx: &mut TestAppContext) {
    let host = host();
    let (dock, cx) = setup(cx, &host);
    cx.update(|w, cx| {
        dock.update(cx, |d, cx| {
            d.open(Tab::panel(Kind::New), w, cx);
        })
    });
    cx.run_until_parked();
    let row = cx
        .debug_bounds("run-script-0")
        .expect("the script is listed")
        .center();
    cx.simulate_click(row, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(called(&host, "terminal_pty_open_events"), 1);
    let calls = host.calls();
    let open = calls
        .iter()
        .find(|c| c.command == "terminal_pty_open_events")
        .unwrap();
    assert_eq!(
        (open.args["title"].as_str(), open.args["cwd"].as_str()),
        (Some("dev"), Some("D:\\demo"))
    );
    let typed: String = calls
        .iter()
        .filter(|c| c.command == "terminal_pty_write")
        .map(|c| c.args["data"].as_str().unwrap())
        .collect();
    assert_eq!(typed, "pnpm run dev\r");
    cx.update(|_, cx| {
        assert_eq!(
            dock.read(cx)
                .tabs()
                .map(|(_, t)| t.kind)
                .collect::<Vec<_>>(),
            [Kind::Terminal]
        )
    });
}

#[gpui_kit::test]
fn a_windows_exit_code_is_an_exit_not_an_error(cx: &mut TestAppContext) {
    let host = host();
    let (dock, cx) = setup(cx, &host);
    cx.update(|w, cx| {
        dock.update(cx, |d, cx| {
            d.open(Tab::panel(Kind::Terminal), w, cx);
        })
    });
    cx.run_until_parked();
    // 0xC000013A, what Windows gives a program ended with Ctrl+C.
    host.emit(
        "terminal-pty-1",
        json!({"kind": "exit", "code": 3221225786u32}),
    );
    cx.run_until_parked();
    cx.update(|w, cx| {
        let term = dock.read(cx).terminal().unwrap();
        // An exited shell closes at once, with no question and no second look.
        term.update(cx, |t, cx| t.request_close(1, w, cx));
        assert_eq!(term.read(cx).count(), 0);
    });
    assert_eq!(called(&host, "terminal_pty_running"), 0);
}

#[gpui_kit::test]
fn a_running_program_is_named_and_cancel_keeps_it(cx: &mut TestAppContext) {
    let host = host();
    host.answer(
        "terminal_pty_running",
        json!([{"pid": 9, "name": "node.exe"}]),
    )
    .answer("terminal_pty_kill", Value::Null);
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let term = std::rc::Rc::new(std::cell::RefCell::new(None));
    let (made, source) = (term.clone(), host.clone());
    // Inside the Kit's root, which is what draws a confirmation.
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| Terminal::new(source, None, cx));
        *made.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    let term = term.borrow().clone().unwrap();
    let ask = |cx: &mut VisualTestContext| {
        cx.update(|w, cx| term.update(cx, |t, cx| t.request_close(1, w, cx)));
        cx.run_until_parked();
    };
    ask(cx);
    assert_eq!(called(&host, "terminal_pty_running"), 1);
    assert_eq!(called(&host, "terminal_pty_kill"), 0);
    assert!(cx.update(|w, cx| w.has_active_dialog(cx)));
    // Enter presses the focused button, which is Cancel.
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(called(&host, "terminal_pty_kill"), 0);
    cx.update(|_, cx| assert_eq!(term.read(cx).count(), 1));
}

#[test]
fn the_view_stays_put_while_output_arrives() {
    let mut screen = Screen::new(5, 20);
    for i in 0..100 {
        screen.feed(format!("line {i}\r\n").as_bytes());
    }
    assert!(screen.scroll(20));
    let held = screen.vt().contents();
    for i in 100..140 {
        screen.feed(format!("line {i}\r\n").as_bytes());
    }
    assert_eq!(screen.vt().contents(), held);
    assert_eq!(screen.missed(), 40);
    screen.end();
    assert!(screen.vt().contents().contains("line 139"));
}

#[gpui_kit::test]
fn a_shell_that_cannot_start_says_why(cx: &mut TestAppContext) {
    let host = host();
    host.fail("terminal_pty_open_events", "No pwsh shell is set up.");
    let (dock, cx) = setup(cx, &host);
    cx.update(|w, cx| {
        dock.update(cx, |d, cx| {
            d.open(Tab::panel(Kind::Terminal), w, cx);
        })
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        let term = dock.read(cx).terminal().unwrap();
        assert_eq!(
            term.read(cx).error(),
            Some("This terminal could not start: No pwsh shell is set up.")
        );
    });
    assert!(
        cx.debug_bounds("terminal-error").is_some(),
        "the reason is on screen"
    );
}

#[gpui_kit::test]
fn the_right_click_menu_selects_copies_and_pastes(cx: &mut TestAppContext) {
    let host = host();
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let made = std::rc::Rc::new(std::cell::RefCell::new(None));
    let (slot, source) = (made.clone(), host.clone());
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| Terminal::new(source, None, cx));
        *slot.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    host.emit(
        "terminal-pty-1",
        json!({"kind": "data", "data": "PS D:\\demo> dir"}),
    );
    cx.run_until_parked();
    let at = cx.debug_bounds("vt").unwrap().center();
    // Menu rows are chosen with the keys: down to the row, then Enter.
    let choose = |cx: &mut VisualTestContext, downs: usize| {
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        cx.run_until_parked();
        for _ in 0..downs {
            cx.simulate_keystrokes("down");
        }
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    };
    let term = made.borrow().clone().unwrap();
    let selected = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| term.read(cx).with_screen(|s| s.text()).unwrap())
    };
    // With nothing selected, Copy is off and the first row the keys reach is Paste.
    cx.write_to_clipboard(ClipboardItem::new_string("echo hi".into()));
    choose(cx, 1);
    assert!(
        host.calls()
            .iter()
            .any(|c| c.command == "terminal_pty_write" && c.args["data"] == "echo hi"),
        "Paste"
    );
    // Select all, then Copy (now the first row), which clears the selection.
    choose(cx, 2);
    assert!(
        selected(cx).unwrap().contains("PS D:\\demo> dir"),
        "Select all"
    );
    choose(cx, 1);
    assert!(
        cx.read_from_clipboard()
            .unwrap()
            .text()
            .unwrap()
            .contains("PS D:\\demo> dir"),
        "Copy"
    );
    assert_eq!(selected(cx), None);
    // Clear terminal is last and asks first.
    choose(cx, 3);
    assert!(
        cx.update(|w, cx| w.has_active_dialog(cx)),
        "Clear terminal asks"
    );
}

/// Closing the whole Terminal tab asks only when something is running, and
/// names it.
#[gpui_kit::test]
fn closing_the_tab_asks_only_about_running_programs(cx: &mut TestAppContext) {
    let host = host();
    host.answer(
        "terminal_pty_running",
        json!([{"pid": 9, "name": "node.exe"}]),
    )
    .answer("terminal_pty_kill", Value::Null);
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let made = std::rc::Rc::new(std::cell::RefCell::new(None));
    let (slot, source) = (made.clone(), host.clone());
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let dock = cx.new(|cx| {
            Dock::new(
                source,
                Registry::default().with_terminal(Some("D:\\demo".into())),
                Surface::Build,
                cx,
            )
        });
        *slot.borrow_mut() = Some(dock.clone());
        Root::new(dock, window, cx)
    });
    cx.simulate_resize(size(theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT));
    let dock = made.borrow().clone().unwrap();
    let close = |cx: &mut VisualTestContext| {
        cx.update(|w, cx| {
            dock.update(cx, |d, cx| {
                d.open(Tab::panel(Kind::Terminal), w, cx);
            })
        });
        cx.run_until_parked();
        cx.update(|w, cx| {
            dock.update(cx, |d, cx| {
                d.open(Tab::panel(Kind::Terminal), w, cx);
                d.close(d.active().unwrap(), w, cx);
            })
        });
        cx.run_until_parked();
    };
    close(cx);
    assert_eq!(called(&host, "terminal_pty_kill"), 0);
    assert!(cx.update(|w, cx| w.has_active_dialog(cx)), "asked first");
    cx.update(|w, cx| w.close_dialog(cx));
    cx.run_until_parked();
    cx.update(|_, cx| assert!(dock.read(cx).terminal().is_some()));
    host.answer("terminal_pty_running", json!([]));
    close(cx);
    assert!(!cx.update(|w, cx| w.has_active_dialog(cx)));
    assert_eq!(called(&host, "terminal_pty_kill"), 1);
    cx.update(|_, cx| assert!(dock.read(cx).terminal().is_none()));
}

/// What the message box's `@` menu is given.
#[gpui_kit::test]
fn the_dock_lists_its_running_terminals(cx: &mut TestAppContext) {
    let host = host();
    let (dock, cx) = setup(cx, &host);
    cx.update(|_, cx| assert!(dock.read(cx).terminals(cx).is_empty()));
    cx.update(|w, cx| {
        dock.update(cx, |d, cx| {
            d.open(Tab::panel(Kind::Terminal), w, cx);
        })
    });
    cx.run_until_parked();
    host.emit(
        "terminal-pty-1",
        json!({"kind": "data", "data": "one\r\ntwo\r\n"}),
    );
    cx.run_until_parked();
    cx.update(|_, cx| {
        let open = dock.read(cx).terminals(cx);
        assert_eq!(open.len(), 1);
        assert_eq!((open[0].id.as_str(), open[0].shell.as_str()), ("1", "pwsh"));
        assert_eq!(open[0].folder.as_deref(), Some("D:\\demo"));
        assert_eq!(dock.read(cx).terminal_lines("1", 1, cx).as_deref(), Some("two"));
    });
    host.emit("terminal-pty-1", json!({"kind": "exit", "code": 0}));
    cx.run_until_parked();
    cx.update(|_, cx| assert!(dock.read(cx).terminals(cx).is_empty()));
}
