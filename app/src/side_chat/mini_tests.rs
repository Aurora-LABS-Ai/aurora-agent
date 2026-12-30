//! A real chat in the small window, over the real engine and a made-up model.
//! Run from `wake/agents_tests.rs`, which has both: the engine's data folder is
//! one for the whole test program.

use std::time::Duration;

use aurora_engine_link::EngineLink;
use aurora_host::Host as _;
use gpui_kit::test::TestWindowExt as _;
use aurora_theme as theme;
use gpui_kit::{size, Entity, Modifiers, VisualTestContext};
use serde_json::json;

use crate::shell::Shell;
use crate::wake::agents::window_tests::{a_while, told, until, Heard, MODEL};

/// Draw a window a few times and press what is there.
fn press(cx: &mut VisualTestContext, name: &'static str) {
    until(cx, name, |cx| {
        cx.update(|window, cx| window.render_frame(cx));
        cx.debug_bounds(name).is_some()
    });
    let at = cx.debug_bounds(name).expect("drawn");
    cx.simulate_click(at.center(), Modifiers::default());
    cx.run_until_parked();
}

fn small_window(cx: &mut VisualTestContext, shell: &Entity<Shell>) -> VisualTestContext {
    until(cx, "the small window", |cx| shell.read_with(cx, |s, _| s.side_chats.small().is_some()));
    let window = shell.read_with(cx, |s, _| s.side_chats.mini.borrow().as_ref().expect("open").window);
    let mut small = VisualTestContext::from_window(window, cx);
    // Room for all of it: a test's window does not follow its content.
    small.simulate_resize(size(theme::MINI_WIDTH, theme::MINI_WIDTH * 2.));
    until(cx, "the chat read", |cx| {
        shell.read_with(cx, |s, cx| {
            let chat = s.side_chats.small().expect("open");
            chat.read(cx).ready(cx)
        })
    });
    small
}

fn folded(cx: &VisualTestContext, shell: &Entity<Shell>) -> bool {
    shell.read_with(cx, |s, cx| {
        s.side_chats.mini.borrow().as_ref().expect("open").mini.read(cx).standing().0
    })
}

/// `first` is open in the big window.
pub(crate) fn a_chat_in_the_small_window(
    cx: &mut VisualTestContext,
    shell: &Entity<Shell>,
    link: &EngineLink,
    project: &str,
    (first, second): (&str, &str),
    heard: &Heard,
) {
    let idle = |cx: &mut VisualTestContext| {
        until(cx, "the reply ending", |cx| {
            shell.read_with(cx, |s, _| !s.running.contains_key(first) && !s.sending)
        });
    };
    press(cx, "open-mini");
    let mut small = small_window(cx, shell);

    // Written there: it goes to this chat, and the question comes back there.
    press(&mut small, "mini-reply");
    small.simulate_input("ask me");
    let writing = shell.read_with(cx, |s, cx| s.side_chats.mini_is_writing(first, cx));
    assert!(writing, "a chat being written to is not woken");
    small.simulate_keystrokes("enter");
    press(&mut small, "option-0-1");
    assert!(!folded(cx, shell), "a question opens it");
    press(&mut small, "questions-go");
    idle(cx);
    assert!(!folded(cx, shell), "and so does the reply");
    until(cx, "the big window's question gone", |cx| {
        shell.read_with(cx, |s, cx| !s.prompts.read(cx).is_waiting())
    });
    let saved = pollster::block_on(link.call("thread_load", json!({ "threadId": first }))).expect("chat");
    let saved = saved["messages"].to_string();
    assert!(saved.contains("ask me") && saved.contains("MP3"), "{saved}");

    // A background command that ends while the big window shows another chat.
    cx.update(|_, cx| shell.update(cx, |s, cx| s.open_chat(second, cx)));
    pollster::block_on(link.send(project, first, "job small wake yes", MODEL)).expect("sent");
    until(cx, "the wake in the small window", |_| told(heard, "small") == 1);
    idle(cx);

    // Back to the big window: this chat, with what was typed.
    press(&mut small, "mini-reply");
    small.simulate_input("not sent yet");
    press(&mut small, "mini-expand");
    until(cx, "the big window's chat", |cx| {
        cx.update(|window, cx| window.render_frame(cx));
        shell.read_with(cx, |s, cx| {
            s.selected.as_deref() == Some(first) && s.composer.read(cx).text(cx) == "not sent yet"
        })
    });
    assert!(shell.read_with(cx, |s, _| s.side_chats.small().is_none()));

    // Closed instead: the words go on after what is there already.
    press(cx, "open-mini");
    let mut small = small_window(cx, shell);
    press(&mut small, "mini-reply");
    small.simulate_input("nor this");
    press(&mut small, "mini-close");
    cx.update(|window, cx| {
        let composer = shell.read(cx).composer.clone();
        assert_eq!(composer.read(cx).text(cx), "not sent yet\nnor this");
        composer.update(cx, |composer, cx| composer.set_text("", window, cx));
    });
    a_while(cx, Duration::from_millis(200));
}
