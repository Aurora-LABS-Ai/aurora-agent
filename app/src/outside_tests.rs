//! A task sent from outside as the window shows it, a second start's folder, and
//! the Account button. The first two need a real engine, so they run in a
//! program of their own on a made-up Aurora folder, with a made-up model that
//! is a small server inside it and a presence name of its own.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use aurora_engine_link::EngineLink;
use aurora_host::Host as _;
use aurora_lib::cli_delegate::inbox::Inbox;
use aurora_lib::cli_delegate::ops::dispatch;
use aurora_lib::cli_delegate::owner::thread_of;
use aurora_lib::cli_delegate::task::{Delivery, ResultKind, TaskMode, TaskSender};
use gpui_kit::component::Root;
use gpui_kit::{px, size, AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext};
use pollster::block_on;
use serde_json::{json, Value};

use crate::{command, options::Options, pages::Page, shell::Shell, single_start::Asked};

const CHILD: &str = "AURORA_OUTSIDE_WINDOW_CHILD";

fn open(cx: &mut TestAppContext, options: Options) -> (Entity<Shell>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        command::bind_keys(cx);
        aurora_editor::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
    });
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|cx| Shell::new(options, Instant::now(), window, cx));
        made = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.run_until_parked();
    (made.expect("made"), cx)
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(bounds.center(), Modifiers::default());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn account_opens_the_profile_and_settings_leaves_it(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx, Options { sample: true, ..Options::default() });
    let shown = |cx: &mut VisualTestContext| shell.read_with(cx, |s, cx| (s.page, s.account_shown(cx)));
    click(cx, "rail-account");
    assert_eq!(shown(cx), (Page::Settings, true));
    click(cx, "rail-home");
    click(cx, "rail-settings");
    assert_eq!(shown(cx), (Page::Settings, false), "Settings is never left on Account's page");
    click(cx, "rail-account");
    assert_eq!(shown(cx), (Page::Settings, true));
}

// ── With a real engine ───────────────────────────────────────────────────

/// Answers every request with "All done."
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}/v1", listener.local_addr().expect("address"));
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().expect("stream"));
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).expect("body");
                let chunk = |delta: Value, finish: Value| {
                    json!({"id": "x", "object": "chat.completion.chunk",
                        "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
                        "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}})
                };
                let body = format!(
                    "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
                    chunk(json!({"role": "assistant", "content": "All done."}), Value::Null),
                    chunk(json!({}), json!("stop"))
                );
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
            });
        }
    });
    url
}

fn until(cx: &mut VisualTestContext, what: &str, mut ready: impl FnMut(&mut VisualTestContext) -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        // A test window's clock moves only when told to.
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        if ready(cx) {
            return;
        }
        assert!(Instant::now() < end, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn send(inbox: &Inbox, project: &Path, prompt: &str, thread: Option<&str>) -> String {
    dispatch::send(
        inbox,
        dispatch::DispatchOrder {
            prompt: prompt.to_string(),
            workspace: project.to_path_buf(),
            thread_id: thread.map(str::to_string),
            model: None,
            mode: TaskMode::Agent,
            delivery: Delivery::AfterTurn,
            sender: TaskSender::default(),
            out_path: None,
        },
    )
    .expect("dispatched")
    .id
}

fn set_up(url: &str) {
    let (link, _events) = EngineLink::start().expect("engine");
    let call = |command: &str, args: Value| {
        block_on(link.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let mut provider = aurora_models::sample::provider("fake", "Made-up", "not-a-real-key", true);
    provider["baseUrl"] = json!(url);
    call("save_provider", json!({ "provider": provider }));
    call("upsert_provider_model", json!({ "model": aurora_models::sample::model("fake", "fake-a", 0) }));
    call(
        "save_app_settings_entries",
        json!({ "entries": [["selectedModel", "fake:fake-a"], ["agentExecutionMode", "agent"]] }),
    );
}

#[gpui_kit::test]
fn a_task_and_a_folder_in_a_program_of_its_own(cx: &mut TestAppContext) {
    let Some(dir) = std::env::var_os(CHILD).map(PathBuf::from) else {
        return;
    };
    let inbox = Inbox::open();
    assert!(inbox.dir().starts_with(&dir), "the inbox must be the made-up one");
    let (project, other) = (dir.join("project"), dir.join("other"));
    for folder in [&project, &other] {
        std::fs::create_dir_all(folder).expect("folder");
    }
    set_up(&serve());
    cx.executor().allow_parking();
    let options = Options { data: Some(dir.to_string_lossy().into_owned()), quiet: true, ..Options::default() };
    let (shell, cx) = open(cx, options);
    let ran = |cx: &mut VisualTestContext, id: &str| {
        until(cx, "the task to end", |_| inbox.outcome(id).is_some());
        assert_eq!(inbox.outcome(id), Some(ResultKind::Success));
        thread_of(&inbox, id).expect("its chat")
    };
    let root_of = |cx: &mut VisualTestContext, chat: &str| {
        shell.read_with(cx, |s, _| s.rail.find(chat).map(|(project, _)| PathBuf::from(&project.root)))
    };

    // On Home the window goes to the task's chat, in its project.
    let first_task = send(&inbox, &project, "tidy the notes", None);
    let first = ran(cx, &first_task);
    until(cx, "the chat on screen", |cx| shell.read_with(cx, |s, _| s.selected.as_ref() == Some(&first)));
    assert_eq!(root_of(cx, &first), Some(project.clone()));
    assert_eq!(shell.read_with(cx, |s, _| s.page), Page::Home);
    until(cx, "the reply to end on screen", |cx| shell.read_with(cx, |s, _| s.running.is_empty()));

    // Another page stays where it is; the chat is listed.
    shell.update_in(cx, |s, _, cx| s.show_page(Page::Settings, cx));
    let second_task = send(&inbox, &project, "and the drafts", None);
    let second = ran(cx, &second_task);
    until(cx, "the listed chat", |cx| root_of(cx, &second).is_some());
    assert_eq!(
        shell.read_with(cx, |s, _| (s.page, s.selected.clone())),
        (Page::Settings, Some(first.clone()))
    );

    // A follow-up goes to its own chat.
    shell.update_in(cx, |s, _, cx| s.show_page(Page::Home, cx));
    let follow = send(&inbox, &project, "one more thing", Some(&second));
    assert_eq!(ran(cx, &follow), second);
    until(cx, "the follow-up's chat", |cx| shell.read_with(cx, |s, _| s.selected.as_ref() == Some(&second)));
    assert_eq!(shell.read_with(cx, |s, _| s.rail.groups.len()), 1, "one project, listed once");

    // What a second start of the program asks.
    shell.update_in(cx, |s, _, cx| {
        s.show_page(Page::Settings, cx);
        s.second_start(Asked { folder: Some(other.to_string_lossy().into_owned()), front: false }, cx);
    });
    until(cx, "a new chat in the folder", |cx| {
        let chat = shell.read_with(cx, |s, _| s.selected.clone());
        chat.is_some_and(|chat| root_of(cx, &chat) == Some(other.clone()))
    });
    assert_eq!(shell.read_with(cx, |s, _| s.page), Page::Home);
}

#[test]
fn a_task_from_outside_opens_its_chat_and_a_second_start_its_folder() {
    let dir = tempfile::tempdir().expect("folder");
    let output = std::process::Command::new(std::env::current_exe().expect("this program"))
        .args(["outside_tests::a_task_and_a_folder_in_a_program_of_its_own", "--exact", "--nocapture"])
        .env(CHILD, dir.path())
        .env("AURORA_DATA_ROOT", dir.path().join("data"))
        .env("AURORA_PRESENCE_KEY", format!("aurora-test-window-{}", std::process::id()))
        .env("AURORA_WINDOW_FOLDER", dir.path().join("window"))
        .env("AURORA_QUIET_PATHS", "1")
        .env("HTTP_PROXY", "http://127.0.0.1:9")
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("ALL_PROXY", "http://127.0.0.1:9")
        .env("NO_PROXY", "127.0.0.1,localhost")
        .output()
        .expect("started");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && said.contains("1 passed"),
        "{said}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
