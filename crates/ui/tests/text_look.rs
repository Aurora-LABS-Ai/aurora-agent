//! A model's text has one look. The drawing library's plain style is made for a
//! light window: a place that built its own from it, and forgot a colour, drew
//! every code word as white on white in the Canvas (2026-12-30).

use std::fs;
use std::path::{Path, PathBuf};

/// The only places that start from the plain style: the shared look itself, and
/// the box around a code block, which holds nothing but code.
const ALLOWED: &[&str] = &["crates/ui/src/reply.rs", "crates/transcript/src/markdown.rs"];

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

#[test]
fn only_the_shared_look_starts_from_the_plain_style() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("the repository");
    let mut all = Vec::new();
    files(&root.join("app/src"), &mut all);
    for package in fs::read_dir(root.join("crates")).expect("crates").flatten() {
        files(&package.path().join("src"), &mut all);
    }
    assert!(all.len() > 300, "the source was not found: {}", all.len());
    let wrong: Vec<String> = all
        .iter()
        .filter(|path| {
            let text = fs::read_to_string(path).expect("read");
            text.lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .any(|line| line.contains("TextViewStyle::default()") || line.contains("TextViewStyle::new("))
        })
        .map(|path| path.strip_prefix(root).expect("inside").to_string_lossy().replace('\\', "/"))
        .filter(|name| !ALLOWED.contains(&name.as_str()))
        .collect();
    assert!(wrong.is_empty(), "use ui::reply_style: {wrong:?}");
}
