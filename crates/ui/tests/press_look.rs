//! Pressed, nothing goes quieter than it was under the pointer. A thought in the
//! chat did: its title lit up when the pointer came, fell back to grey while the
//! button was held and lit up again on release, so every click blinked (Alvan's
//! recording, 2026-12-31). A pressed look keeps the hovered one or goes a step
//! further the same way, as the rows of Zed do.

use std::fs;
use std::path::{Path, PathBuf};

/// The quiet text colours. None of them is a pressed look.
const QUIET: &[&str] = &["text_muted", "text_subtle"];

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|end| end == "rs") {
            out.push(path);
        }
    }
}

/// What stands between the brackets of every `.active(` in `text`, over as many
/// lines as it takes.
fn pressed_looks(text: &str) -> Vec<&str> {
    const OPENS: &str = ".active(";
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(OPENS) {
        let inside = &rest[at + OPENS.len()..];
        let mut depth = 1;
        let end = inside
            .char_indices()
            .find(|(_, c)| {
                match c {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                depth == 0
            })
            .map_or(inside.len(), |(end, _)| end);
        found.push(&inside[..end]);
        rest = &inside[end..];
    }
    found
}

#[test]
fn a_pressed_look_is_found_over_several_lines() {
    let text = "row.hover(|s| s.bg(a))\n    .active(|s| {\n        s.bg(b)\n            .text_color(c.text_muted)\n    })\n    .child(x);\ndock.active();";
    let looks = pressed_looks(text);
    assert_eq!(looks.len(), 2, "{looks:?}");
    assert!(looks[0].contains("text_muted") && looks[0].ends_with('}'), "{looks:?}");
    assert_eq!(looks[1], "");
}

#[test]
fn nothing_goes_quiet_while_it_is_pressed() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("the repository");
    let mut all = Vec::new();
    files(&root.join("app/src"), &mut all);
    for package in fs::read_dir(root.join("crates")).expect("crates").flatten() {
        files(&package.path().join("src"), &mut all);
    }
    assert!(all.len() > 300, "the source was not found: {}", all.len());
    let mut seen = 0;
    let mut wrong = Vec::new();
    for path in &all {
        let text: String = fs::read_to_string(path)
            .expect("read")
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for look in pressed_looks(&text) {
            // `dock.active()` and the like ask a question and draw nothing.
            if !look.contains('|') {
                continue;
            }
            seen += 1;
            if QUIET.iter().any(|quiet| look.contains(quiet)) {
                let name = path.strip_prefix(root).expect("inside").to_string_lossy().replace('\\', "/");
                wrong.push(format!("{name}: .active({look})"));
            }
        }
    }
    assert!(seen > 20, "the pressed looks were not found: {seen}");
    assert!(wrong.is_empty(), "pressed, these go quieter than under the pointer: {wrong:#?}");
}
