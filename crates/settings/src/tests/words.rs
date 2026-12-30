//! How much the pages say. They had a paragraph under almost every setting and
//! another over every group ("why the fuck every page have that much amount of
//! text", Alvan, 2026-12-29): one short line now, or none.

use std::path::{Path, PathBuf};

use gpui_kit::TestAppContext;

use super::{database, open};
use crate::catalog::CATALOG;

/// About one line beside a control at the page's usual width.
const LINE: usize = 60;
/// Blocks that say something under their title, on all pages together.
const DESCRIBED: usize = 20;

fn sources(folder: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("the pages").flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, into);
        } else if path.extension().is_some_and(|end| end == "rs") {
            into.push(path);
        }
    }
}

/// What stands in the parentheses that open at the start of `rest`.
fn inside(rest: &str) -> &str {
    let (mut depth, mut quoted, mut escaped) = (0, false, false);
    for (at, letter) in rest.char_indices() {
        match letter {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return &rest[..at];
                }
            }
            _ => {}
        }
    }
    rest
}

/// Read from the source, so that every branch counts, not only what one state
/// of the settings shows.
#[test]
fn no_setting_says_more_than_one_short_line() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root.join("pages"), &mut files);
    files.extend(["look.rs", "file_icons.rs", "tool_icon_choice.rs"].map(|file| root.join(file)));
    let (mut long, mut seen, mut described) = (Vec::new(), 0, 0);
    for file in files {
        let source = std::fs::read_to_string(&file).expect("a source file");
        described += source.matches(".description(").count();
        for call in [".hint(", ".description("] {
            for (at, _) in source.match_indices(call) {
                for words in inside(&source[at + call.len() - 1..]).split('"').skip(1).step_by(2) {
                    seen += 1;
                    if words.chars().count() > LINE {
                        long.push(format!("{}: {words}", file.display()));
                    }
                }
            }
        }
    }
    assert!(seen > 60, "the texts were not found: {seen}");
    assert!(long.is_empty(), "{long:#?}");
    assert!(described <= DESCRIBED, "{described} blocks explain themselves under their title");
}

/// The same for texts put together in code, as the pages first show them.
#[gpui_kit::test]
fn the_pages_as_they_open_say_little(cx: &mut TestAppContext) {
    let mut f = open(database(), None, cx);
    let mut long = Vec::new();
    for entry in CATALOG {
        let view = f.page.clone();
        let blocks = f.cx.update(|_, cx| view.update(cx, |view, cx| view.page_blocks(entry.id, cx)));
        for block in blocks {
            let hints = block.lines.iter().filter_map(|line| line.hint.as_ref());
            for words in hints.chain(block.description.as_ref()) {
                // A path is as long as it is; it can break after every folder.
                if words.chars().count() > LINE && !words.contains('\u{200b}') {
                    long.push(format!("{}: {words}", block.title));
                }
            }
        }
    }
    assert!(long.is_empty(), "{long:#?}");
}
