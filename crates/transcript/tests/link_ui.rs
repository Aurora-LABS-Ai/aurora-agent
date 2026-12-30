//! A click on a link in a reply: a web address reaches the browser, nothing
//! else reaches Windows.

use aurora_chat_model::{Item, Transcript};
use aurora_transcript::TranscriptView;
use gpui_kit::component::Root;
use gpui_kit::{point, px, size, AppContext as _, Modifiers, TestAppContext};

fn clicked(href: &str, cx: &mut TestAppContext) -> Option<String> {
    clicked_in(format!("[open this link now please]({href})"), cx)
}

fn clicked_in(markdown: String, cx: &mut TestAppContext) -> Option<String> {
    cx.update(|cx| {
        gpui_kit::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
    });
    let mut view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(|cx| TranscriptView::new(window, cx));
        view = Some(transcript.clone());
        Root::new(transcript, window, cx)
    });
    cx.simulate_resize(size(px(820.), px(600.)));
    let view = view.expect("a view");
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.show(
                Transcript {
                    chat_id: "test".into(),
                    title: "Test".into(),
                    items: vec![Item::Assistant { id: "r".into(), markdown }],
                },
                cx,
            )
        })
    });
    cx.run_until_parked();
    let bounds = cx.debug_bounds("prose-r").expect("the reply is drawn");
    let at = point(bounds.left() + px(30.), bounds.top() + px(10.)); // theme-exempt: inside the first words
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
    cx.opened_url()
}

#[gpui_kit::test]
fn a_web_link_opens(cx: &mut TestAppContext) {
    assert_eq!(clicked("https://example.com", cx).as_deref(), Some("https://example.com"));
}

#[gpui_kit::test]
fn a_file_link_never_reaches_windows(cx: &mut TestAppContext) {
    assert_eq!(clicked("file:///C:/Windows/System32/calc.exe", cx), None);
}

/// Alvan, 2026-12-28: a file named in a reply opens in the panel.
#[gpui_kit::test]
fn a_file_named_as_code_opens_in_the_window(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("aurora-named-{}", std::process::id()));
    std::fs::create_dir_all(root.join("src")).expect("folder");
    std::fs::write(root.join("src/a_long_enough_name.rs"), "x").expect("file");
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let (seen, project) = (opened.clone(), root.clone());
    cx.update(|cx| {
        aurora_ui::set_link_project(cx, Some(project));
        aurora_ui::on_open_file(cx, move |path, _, _| seen.borrow_mut().push(path));
        aurora_transcript::set_chat_files(cx, "test", vec!["src/a_long_enough_name.rs".into()]);
    });
    assert_eq!(clicked_in("`src/a_long_enough_name.rs` is new".into(), cx), None);
    assert_eq!(opened.borrow().len(), 1, "its path");
    assert_eq!(clicked_in("`a_long_enough_name.rs` is new".into(), cx), None);
    assert_eq!(opened.borrow().len(), 2, "its name, for a file of this chat");
    assert_eq!(clicked_in("`no_such_file_here.rs` is new".into(), cx), None);
    assert_eq!(opened.borrow().len(), 2, "no such file");
    assert_eq!(opened.borrow()[0], root.join("src").join("a_long_enough_name.rs"));
    let _ = std::fs::remove_dir_all(root);
}
