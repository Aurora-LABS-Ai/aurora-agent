//! The checklist and background-run chips against the engine's payloads.
use aurora_host::FakeHost;
use aurora_panels::chips::{BackgroundRuns, Checklist, RunsEvent};
use aurora_theme as theme;
use gpui_kit::{size, Modifiers, TestAppContext, VisualTestContext};
use serde_json::{json, Value};
use std::{cell::RefCell, rc::Rc, sync::Arc};

fn init(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
}

fn task(id: &str, content: &str, status: &str) -> Value {
    json!({"id": id, "content": content, "activeForm": format!("Doing {content}"), "status": status, "description": null})
}

fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
}

#[gpui_kit::test]
fn checklist_counts_holds_and_dismisses(cx: &mut TestAppContext) {
    init(cx);
    let host = Arc::new(FakeHost::new());
    host.answer(
        "todo_list_for_thread",
        json!([
            task("t1", "one", "completed"),
            task("t2", "two", "in_progress"),
            task("t3", "three", "cancelled")
        ]),
    );
    let source = host.clone();
    let (list, cx) = cx.add_window_view(move |_, cx| Checklist::new(source, cx));
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    let read = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let list = list.read(cx);
            (list.progress(), list.running(), list.title())
        })
    };
    assert_eq!(read(cx).0, None);
    cx.update(|_, cx| list.update(cx, |l, cx| l.set_chat(Some("a".into()), false, cx)));
    settle(cx);
    // Cancelled counts as closed; a task left open by an ended turn is held.
    assert_eq!(
        read(cx),
        (
            Some((2, 3)),
            false,
            Some("Paused — two, 2 of 3 done".into())
        )
    );
    cx.update(|_, cx| list.update(cx, |l, cx| l.set_chat(Some("a".into()), true, cx)));
    assert_eq!(
        read(cx),
        (Some((2, 3)), true, Some("Doing two — 2 of 3 done".into()))
    );
    // Another chat's write changes nothing here.
    host.emit(
        "agent_todo_write",
        json!({"threadId": "b", "todos": [task("t1", "x", "pending")]}),
    );
    settle(cx);
    assert_eq!(read(cx).0, Some((2, 3)));
    host.emit(
        "agent_todo_write",
        json!({"threadId": "a", "todos": [task("t1", "one", "completed")]}),
    );
    settle(cx);
    assert_eq!(read(cx).2, Some("Tasks complete — 1 of 1".into()));
    // Clicking the chip pins the card; its × hides the list until the next write.
    let chip = cx.debug_bounds("tasks-popup").expect("chip").center();
    cx.simulate_click(chip, Modifiers::default());
    settle(cx);
    assert!(cx.debug_bounds("tasks-popup-card").is_some());
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(cx.debug_bounds("tasks-popup-card").is_none());
    host.emit("agent_todo_write", json!({"threadId": "a", "todos": []}));
    settle(cx);
    assert_eq!(read(cx).0, None);
}

#[gpui_kit::test]
fn background_runs_stop_and_dismiss(cx: &mut TestAppContext) {
    init(cx);
    let run = |id: &str, status: &str, code: Option<i32>| {
        json!({
        "processId": id, "requestId": id, "threadId": "a", "title": format!("run {id}"),
        "command": "pnpm dev", "outputFile": "D:\\logs\\p.log", "startedAtMs": 1, "status": status, "exitCode": code})
    };
    let host = Arc::new(FakeHost::new());
    host.answer("shell_background_runs", json!({"projectDir": "d--demo", "runs": [run("p1", "running", None), run("p2", "exited", Some(1))]}))
        .answer("read_file_content", json!("\u{1b}[32mready\u{1b}[0m\n"))
        .answer("cancel_command_stream", json!({"stopped": false, "error": "access denied"}))
        .answer("shell_background_run_dismiss", Value::Null);
    let source = host.clone();
    let stopped = Rc::new(RefCell::new(Vec::new()));
    let seen = stopped.clone();
    let (runs, cx) = cx.add_window_view(move |_, cx| {
        let this = cx.entity();
        cx.subscribe(&this, move |_, _, event: &RunsEvent, _| {
            let RunsEvent::Stopped(run) = event;
            seen.borrow_mut().push(run.thread_id.clone());
        })
        .detach();
        BackgroundRuns::new(source, cx)
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    let counts = |cx: &mut VisualTestContext| cx.update(|_, cx| runs.read(cx).counts());
    cx.update(|_, cx| runs.update(cx, |r, cx| r.set_project(Some("D:\\demo".into()), cx)));
    settle(cx);
    assert_eq!(counts(cx), Some((1, 2)));
    // Another project's push is ignored.
    host.emit(
        "background-runs-changed",
        json!({"projectDir": "other", "runs": []}),
    );
    settle(cx);
    assert_eq!(counts(cx), Some((1, 2)));
    let click = |cx: &mut VisualTestContext, name: &'static str| {
        let at = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{name}"))
            .center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    };
    click(cx, "runs-popup");
    click(cx, "run-0");
    assert!(host
        .calls()
        .iter()
        .any(|c| c.command == "read_file_content"));
    // A stop that fails keeps the run running and tells nobody.
    click(cx, "run-act-0");
    assert_eq!(counts(cx), Some((1, 2)));
    assert!(stopped.borrow().is_empty());
    host.answer("cancel_command_stream", json!({"stopped": true}));
    click(cx, "run-act-0");
    assert_eq!(counts(cx), Some((0, 2)));
    assert_eq!(*stopped.borrow(), [Some("a".to_owned())]);
    click(cx, "run-act-1");
    assert_eq!(counts(cx), Some((0, 1)));
    let dismissed = host
        .calls()
        .into_iter()
        .find(|c| c.command == "shell_background_run_dismiss")
        .unwrap();
    assert_eq!(dismissed.args["processId"], "p2");
    // Chat has no runs.
    cx.update(|_, cx| runs.update(cx, |r, cx| r.set_project(None, cx)));
    assert_eq!(counts(cx), None);
}

/// A new list shows itself for 3.5 seconds, then puts itself away.
#[gpui_kit::test]
fn a_changed_checklist_reveals_itself_for_three_and_a_half_seconds(cx: &mut TestAppContext) {
    init(cx);
    let host = Arc::new(FakeHost::new());
    host.answer("todo_list_for_thread", json!([]));
    let source = host.clone();
    let (list, cx) = cx.add_window_view(move |_, cx| Checklist::new(source, cx));
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    cx.update(|_, cx| list.update(cx, |l, cx| l.set_chat(Some("a".into()), true, cx)));
    settle(cx);
    // The pointer away from the chip: resting on it would hold the card open.
    cx.simulate_mouse_move(
        gpui_kit::point(theme::COLUMN_WIDTH / 2., theme::WINDOW_HEIGHT - gpui_kit::px(4.)),
        None,
        Modifiers::default(),
    );
    host.emit(
        "agent_todo_write",
        json!({"threadId": "a", "todos": [task("t1", "one", "in_progress")]}),
    );
    settle(cx);
    assert!(cx.debug_bounds("tasks-popup-card").is_some(), "revealed");
    let single = cx.debug_bounds("tasks-heading").expect("heading").size.height;
    let long = "Trace image and scrolling behavior\nwithout hiding the task count or close button";
    host.emit("agent_todo_write", json!({"threadId": "a", "todos": [task("t1", long, "in_progress")]}));
    settle(cx);
    let heading = cx.debug_bounds("tasks-heading").expect("long heading");
    let count = cx.debug_bounds("tasks-count").expect("task count");
    assert_eq!(heading.size.height, single);
    assert!(heading.right() < count.left());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(3400));
    settle(cx);
    assert!(cx.debug_bounds("tasks-popup-card").is_some(), "still there");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    settle(cx);
    assert!(cx.debug_bounds("tasks-popup-card").is_none(), "put away");
}

#[gpui_kit::test]
fn an_open_output_is_read_every_second_while_its_run_lives(cx: &mut TestAppContext) {
    init(cx);
    let host = Arc::new(FakeHost::new());
    let run = |status: &str| {
        json!({"projectDir": "d--demo", "runs": [{"processId": "p1", "requestId": "p1", "threadId": "a",
            "title": "dev", "command": "pnpm dev", "outputFile": "D:\\logs\\p.log", "startedAtMs": 1,
            "status": status, "exitCode": null}]})
    };
    host.answer("shell_background_runs", run("running"))
        .answer("read_file_content", json!(""));
    let source = host.clone();
    let (runs, cx) = cx.add_window_view(move |_, cx| BackgroundRuns::new(source, cx));
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    cx.update(|_, cx| runs.update(cx, |r, cx| r.set_project(Some("D:\\demo".into()), cx)));
    settle(cx);
    let reads = || host.calls().iter().filter(|c| c.command == "read_file_content").count();
    for name in ["runs-popup", "run-0"] {
        let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name}")).center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }
    let opened = reads();
    assert!(opened >= 1);
    for _ in 0..3 {
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    assert!(reads() >= opened + 3, "{} after {opened}", reads());
    // Once it has ended it is read a last time and then left alone.
    host.answer("shell_background_runs", run("exited"));
    host.emit("background-runs-changed", run("exited"));
    settle(cx);
    for _ in 0..3 {
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    let ended = reads();
    for _ in 0..3 {
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    assert_eq!(reads(), ended);
}

#[gpui_kit::test]
fn output_scrolled_up_stays_where_it_was_put_while_more_is_printed(cx: &mut TestAppContext) {
    init(cx);
    let host = Arc::new(FakeHost::new());
    let lines = |n: usize| (0..n).map(|i| format!("line {i}\n")).collect::<String>();
    host.answer(
        "shell_background_runs",
        json!({"projectDir": "d--demo", "runs": [{"processId": "p1", "requestId": "p1", "threadId": "a",
            "title": "dev", "command": "pnpm dev", "outputFile": "D:\\logs\\p.log", "startedAtMs": 1,
            "status": "running", "exitCode": null}]}),
    )
    .answer("read_file_content", json!(lines(200)));
    let source = host.clone();
    let (runs, cx) = cx.add_window_view(move |_, cx| BackgroundRuns::new(source, cx));
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    cx.update(|_, cx| runs.update(cx, |r, cx| r.set_project(Some("D:\\demo".into()), cx)));
    settle(cx);
    for name in ["runs-popup", "run-0"] {
        let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name}")).center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }
    let poll = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.executor().advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
        }
    };
    poll(cx);
    let at = |cx: &mut VisualTestContext| cx.update(|_, cx| runs.read(cx).output_position("p1")).unwrap();
    let (offset, max) = at(cx);
    assert!(max > gpui_kit::px(0.) && offset == max, "starts at the end: {offset:?} of {max:?}");
    // At the end it follows.
    host.answer("read_file_content", json!(lines(260)));
    poll(cx);
    let (followed, longer) = at(cx);
    assert!(longer > max && followed == longer, "{followed:?} of {longer:?}");
    // Scrolled up, it stays.
    let position = cx.debug_bounds("run-log-0").unwrap().center();
    cx.simulate_event(gpui_kit::ScrollWheelEvent {
        position,
        delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0., 10.)),
        ..Default::default()
    });
    cx.run_until_parked();
    let (put, _) = at(cx);
    assert!(put < longer, "the wheel did not move it: {put:?} of {longer:?}");
    host.answer("read_file_content", json!(lines(400)));
    poll(cx);
    let (kept, longest) = at(cx);
    assert!(longest > longer);
    assert_eq!(kept, put);
}
