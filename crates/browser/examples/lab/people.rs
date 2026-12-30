//! What a person does with a page, done from code (`--input`).
use super::driver::{sleep, Driver};
use crate::engine::{Cursor, PageEvent};
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;
use serde_json::json;
use std::path::Path;
use std::rc::Rc;

pub async fn run(d: &mut Driver, data: &Path, cx: &mut AsyncApp) {
    d.expect(cx, "page loaded", "document.title === 'Input test' && document.readyState === 'complete'", "document.title").await;
    sleep(cx, 300).await;

    // Typing, with the person's clicks first giving the page the keyboard.
    d.click(cx, "one").await;
    for stroke in ["h", "i", "space", "shift-a"] {
        d.key(cx, stroke).await;
    }
    d.expect(cx, "typing", "one.value === 'hi A' || one.value === 'hi a'", "one.value").await;

    // Another layout: the key is 'a' but what it types is Bengali.
    let mut stroke = Keystroke::parse("k").expect("a key");
    stroke.key_char = Some("ক".into());
    d.stroke(cx, stroke).await;
    d.expect(cx, "non-Latin layout", "one.value.endsWith('ক')", "one.value").await;

    // An input method composing, then choosing.
    let surface = d.surface.clone();
    let _ = cx.update_window(d.window, |_, window, cx| {
        surface.update(cx, |s, cx| s.replace_and_mark_text_in_range(None, "にほん", Some(3..3), window, cx));
    });
    d.expect(cx, "input method composing", "seen.composed.includes('start') && one.value.endsWith('にほん')", "one.value").await;
    let _ = cx.update_window(d.window, |_, window, cx| {
        surface.update(cx, |s, cx| s.replace_text_in_range(None, "日本", window, cx));
    });
    d.expect(cx, "input method choosing", "one.value.endsWith('ক日本') && seen.composed.at(-1) === 'end 日本'", "one.value").await;
    let caret = d.events.borrow().iter().rev().find_map(|e| match e {
        PageEvent::Caret { x, y, .. } => Some((*x, *y)),
        _ => None,
    });
    d.check("input method window position", caret.is_some_and(|(x, y)| x > 0 && y >= 0), format!("caret at {caret:?}"));

    // Shortcuts and editing keys.
    d.key(cx, "ctrl-a").await;
    d.key(cx, "z").await;
    d.expect(cx, "ctrl+a replaces all", "one.value === 'z'", "one.value").await;
    d.key(cx, "backspace").await;
    d.expect(cx, "backspace", "one.value === ''", "one.value").await;
    for stroke in ["a", "b", "c", "shift-left", "shift-left"] {
        d.key(cx, stroke).await;
    }
    d.expect(cx, "shift+arrows select", "one.selectionStart === 1 && one.selectionEnd === 3", "[one.selectionStart, one.selectionEnd]").await;
    d.key(cx, "home").await;
    d.key(cx, "delete").await;
    d.expect(cx, "home then delete", "one.value === 'bc'", "one.value").await;
    d.key(cx, "enter").await;
    d.expect(cx, "enter", "seen.submits > 0", "seen.submits").await;
    d.key(cx, "tab").await;
    d.expect(cx, "tab to the next field", "document.activeElement.id === 'two'", "document.activeElement.id").await;
    // With nothing selected a copy changes nothing: only the key is checked.
    d.key(cx, "ctrl-c").await;
    d.expect(cx, "ctrl+c reaches the page", "seen.keys.includes('ctrl+c')", "seen.keys.slice(-3)").await;

    // Selecting with the mouse.
    let (from, to) = (d.at(cx, "words", 0.02).await, d.at(cx, "words", 0.7).await);
    d.drag(cx, from, to).await;
    d.expect(cx, "drag selects text", "getSelection().toString().length > 10", "getSelection().toString()").await;
    let word = d.at(cx, "words", 0.15).await;
    d.mouse(cx, MouseButton::Left, word, 2).await;
    d.expect(cx, "double click selects a word", "/^\\w+ ?$/.test(getSelection().toString())", "getSelection().toString()").await;

    // The pointer's shape.
    let link = d.at(cx, "link", 0.5).await;
    d.send(cx, PlatformInput::MouseMove(MouseMoveEvent { position: link, pressed_button: None, modifiers: Modifiers::default() }));
    sleep(cx, 400).await;
    d.check("cursor over a link", d.saw(|e| matches!(e, PageEvent::Cursor(Cursor::Hand))), "hand");

    // Right-click: Aurora's menu.
    d.mouse(cx, MouseButton::Right, link, 1).await;
    sleep(cx, 500).await;
    let rows = cx.update(|cx| d.surface.read(cx).menu_rows());
    d.check("right-click a link", rows.contains(&"Open link") && rows.contains(&"Copy link address"), format!("{rows:?}"));
    d.key(cx, "escape").await;
    sleep(cx, 200).await;
    let rows = cx.update(|cx| d.surface.read(cx).menu_rows());
    d.check("escape closes the menu", rows.is_empty(), format!("{rows:?}"));
    d.click(cx, "one").await;
    let field = d.at(cx, "one", 0.5).await;
    d.mouse(cx, MouseButton::Right, field, 1).await;
    sleep(cx, 500).await;
    let rows = cx.update(|cx| d.surface.read(cx).menu_rows());
    d.check("right-click a field", rows.contains(&"Paste") && rows.contains(&"Select all"), format!("{rows:?}"));
    d.key(cx, "escape").await;

    // A list the page draws itself.
    d.click(cx, "pick").await;
    sleep(cx, 500).await;
    d.key(cx, "down").await;
    d.key(cx, "enter").await;
    d.expect(cx, "a select's list", "pick.value !== 'alpha'", "pick.value").await;

    // Choosing a file: the test answers in place of the person.
    let file = data.join("chosen.txt");
    let _ = std::fs::write(&file, "made up");
    let chosen = file.clone();
    cx.update(|cx| {
        d.surface.update(cx, |s, _| {
            s.chooser = Rc::new(move |_, _, _| Task::ready(vec![chosen.clone()]));
        })
    });
    d.click(cx, "file").await;
    d.expect(cx, "file choice", "seen.file === 'chosen.txt 7'", "seen.file").await;

    // New windows are never Chromium's to open.
    d.click(cx, "popup").await;
    sleep(cx, 500).await;
    d.check("new window is handed to the window", d.saw(|e| matches!(e, PageEvent::NewWindow(u) if u.contains("#popup"))), "asked, not opened");

    // A download: nothing is written before a yes.
    let saved = data.join("downloads").join("notes.txt");
    let _ = std::fs::create_dir_all(data.join("downloads"));
    let _ = std::fs::remove_file(&saved);
    for (yes, what) in [(false, "download refused"), (true, "download accepted")] {
        d.events.borrow_mut().retain(|e| !matches!(e, PageEvent::Download { .. }));
        d.click(cx, "save").await;
        sleep(cx, 700).await;
        let asked = d.events.borrow().iter().find_map(|e| match e {
            PageEvent::Download { id, name, .. } => Some((*id, name.clone())),
            _ => None,
        });
        let dialog = cx.update_window(d.window, |_, window, cx| window.has_active_dialog(cx)).unwrap_or(false);
        let waiting = !saved.exists();
        if let Some((id, _)) = &asked {
            d.page.answer_download(*id, yes.then(|| saved.clone()));
        }
        let _ = cx.update_window(d.window, |_, window, cx| window.close_dialog(cx));
        sleep(cx, 900).await;
        d.check(what, asked.is_some() && dialog && waiting && saved.exists() == yes,
            format!("asked {:?}, dialog {dialog}, nothing before the answer {waiting}, file after {}", asked.map(|a| a.1), saved.exists()));
    }

    // Drag and drop inside the page.
    let (from, to) = (d.at(cx, "drag", 0.5).await, d.at(cx, "drop", 0.5).await);
    d.drag(cx, from, to).await;
    d.expect(cx, "drag and drop", "seen.dropped === 'carried'", "seen.dropped").await;

    // The keyboard goes between Aurora and the page.
    let has = d.value("document.hasFocus()").await;
    let _ = cx.update_window(d.window, |_, window, cx| window.blur(cx));
    sleep(cx, 300).await;
    let lost = d.value("document.hasFocus()").await;
    d.click(cx, "two").await;
    let back = d.value("document.hasFocus()").await;
    d.check("focus leaves and returns", has == json!(true) && lost == json!(false) && back == json!(true), format!("{has} {lost} {back}"));
    d.click(cx, "file").await;
    for _ in 0..3 {
        d.key(cx, "tab").await;
    }
    sleep(cx, 300).await;
    d.check("tab past the last field leaves the page", d.saw(|e| matches!(e, PageEvent::LeaveFocus { .. })), "reported");
}
