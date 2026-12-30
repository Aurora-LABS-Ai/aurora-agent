//! The agent's edits, as the engine announces them.

use gpui_kit::TestAppContext;
use serde_json::{json, Value};

use crate::testing::TempDir;
use crate::tests::{open, Fixture};

fn event(f: &mut Fixture, event: Value) {
    f.fake
        .emit("agent_event", json!({ "turn_id": "t1", "seq": 1, "event": event }));
    f.cx.run_until_parked();
}

fn delta(f: &mut Fixture, name: &str, arguments: &str) {
    event(
        f,
        json!({ "type": "tool_use_delta", "id": "call", "name": name, "arguments": arguments }),
    );
}

/// The text of the preview over the file, if there is one.
fn preview(f: &mut Fixture) -> Option<String> {
    let document = f.document.clone();
    f.cx.update(|_, cx| {
        document
            .read(cx)
            .agent
            .preview
            .as_ref()
            .map(|p| p.editor.read(cx).text().to_string())
    })
}

fn marked(f: &mut Fixture) -> Vec<usize> {
    let document = f.document.clone();
    f.cx.update(|_, cx| document.read(cx).marked_rows(cx))
}

fn wrote(f: &mut Fixture, path: &std::path::Path, bytes: &[u8]) {
    std::fs::write(path, bytes).unwrap();
    f.fake.emit(
        "agent_file_changed",
        json!({ "path": path.to_str().unwrap(), "kind": "modified", "isDirectory": false }),
    );
    f.cx.run_until_parked();
}

#[gpui_kit::test]
fn an_edit_is_shown_while_written_then_lands_with_its_lines_marked(cx: &mut TestAppContext) {
    let dir = TempDir::new("agent");
    let path = dir.file("a.txt", b"one\r\ntwo\r\nthree\r\n");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.keys("down down end");
    let name = path.to_str().unwrap().replace('\\', "\\\\");
    let begun = format!(r#"{{"path":"{name}","old_string":"two","new_string":"TWO\nand a"#);
    delta(&mut f, "file_edit", &begun);
    assert_eq!(preview(&mut f).as_deref(), Some("one\nTWO\nand a\nthree\n"));
    assert_eq!(f.shown(), "one\ntwo\nthree\n", "the file's text is untouched");
    assert!(!f.dirty());
    f.keys("ctrl-s");
    assert_eq!(std::fs::read(&path).unwrap(), b"one\r\ntwo\r\nthree\r\n");

    delta(&mut f, "file_edit", &format!(r#"{begun}half"}}"#));
    wrote(&mut f, &path, b"one\r\nTWO\r\nand a half\r\nthree\r\n");
    assert_eq!(preview(&mut f), None);
    assert_eq!(f.shown(), "one\nTWO\nand a half\nthree\n");
    assert_eq!(f.cursor(), (3, 5), "still at the end of \"three\"");
    assert_eq!(marked(&mut f), [1]);
    assert!(!f.dirty());
}

#[gpui_kit::test]
fn a_failed_edit_is_taken_back(cx: &mut TestAppContext) {
    let dir = TempDir::new("agent-fail");
    let path = dir.file("a.txt", b"old\n");
    let mut f = open(&path, cx);
    let name = path.to_str().unwrap().replace('\\', "\\\\");
    delta(&mut f, "file_write", &format!(r#"{{"path":"{name}","content":"new"#));
    assert_eq!(preview(&mut f).as_deref(), Some("new"));
    event(
        &mut f,
        json!({ "type": "tool_execution_result", "id": "call", "name": "file_write",
                "input": {}, "content": "refused", "is_error": true }),
    );
    assert_eq!(preview(&mut f), None);
    assert_eq!(f.shown(), "old\n");
    assert_eq!(marked(&mut f), Vec::<usize>::new());

    // A turn that is stopped takes its preview with it.
    delta(&mut f, "file_write", &format!(r#"{{"path":"{name}","content":"new"#));
    f.fake.emit("agent_turn_complete", json!({ "turn_id": "t1" }));
    f.cx.run_until_parked();
    assert_eq!(preview(&mut f), None);
}

#[gpui_kit::test]
fn a_file_with_unsaved_changes_is_never_covered_or_overwritten(cx: &mut TestAppContext) {
    let dir = TempDir::new("agent-dirty");
    let path = dir.file("a.txt", b"old\n");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.type_text("mine ");
    let name = path.to_str().unwrap().replace('\\', "\\\\");
    delta(&mut f, "file_write", &format!(r#"{{"path":"{name}","content":"theirs"#));
    assert_eq!(preview(&mut f), None);
    wrote(&mut f, &path, b"theirs");
    assert_eq!(f.shown(), "mine old\n");
    let document = f.document.clone();
    f.cx.update(|_, cx| {
        assert!(matches!(
            document.read(cx).problem,
            Some(crate::Problem::Conflict { .. })
        ));
    });
}
