//! How much the Providers and Plugins pages say. They explained themselves in
//! about sixty paragraphs (Alvan, 2026-12-29: "why the fuck every page have
//! that much amount of text"): a text is one short sentence or two now.

use std::path::{Path, PathBuf};

/// A line and a bit at the page's usual width.
const MOST: usize = 80;
/// The one text that has to say where to click in another program.
const ALLOWED: [&str; 1] = ["To see your credit, paste the sessionKey cookie"];

fn sources(folder: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("the pages").flatten() {
        let path = entry.path();
        if path.to_string_lossy().contains("tests") {
            continue;
        }
        if path.is_dir() {
            sources(&path, into);
        } else if path.extension().is_some_and(|end| end == "rs") {
            into.push(path);
        }
    }
}

/// Read from the source, so that every branch counts, not only what one state
/// of an account shows.
#[test]
fn no_text_is_a_paragraph() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    sources(&here.join("src"), &mut files);
    sources(&here.join("../plugins/src"), &mut files);
    let (mut long, mut seen) = (Vec::new(), 0);
    for file in files {
        let source = std::fs::read_to_string(&file).expect("a source file");
        for line in source.lines().filter(|line| !line.trim_start().starts_with("//")) {
            for words in line.split('"').skip(1).step_by(2) {
                let sentence = words.contains(' ') && words.starts_with(|c: char| c.is_uppercase() || c == '{');
                if !sentence {
                    continue;
                }
                seen += 1;
                if words.chars().count() > MOST && !ALLOWED.iter().any(|start| words.starts_with(start)) {
                    long.push(format!("{}: {words}", file.display()));
                }
            }
        }
    }
    assert!(seen > 200, "the texts were not found: {seen}");
    assert!(long.is_empty(), "{long:#?}");
}
