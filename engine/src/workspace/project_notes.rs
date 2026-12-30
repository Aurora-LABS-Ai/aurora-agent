//! A project's notes files, named with their size at the start of a chat.
//!
//! Projects here keep durable notes in `.knowledge/knowledge.md` and
//! `.knowledge/lesson.md`, often git-ignored, so git holds no copy. An agent
//! that never learns they exist treats them as new files: on 2026-10-25 one
//! replaced 2,005 lines of `lesson.md` with 12, and on 2026-11-01 another tried
//! to create a 4,583-line `knowledge.md` because a shortened folder listing hid
//! it. This module finds them so the conversation's first message can say so.
//!
//! Facts only (path and line count). What to do with the notes is the user's
//! own rules' business, not Aurora's.

use std::path::{Path, PathBuf};

/// The notes files looked for inside each `.knowledge` folder.
const NOTE_FILES: &[&str] = &["knowledge.md", "lesson.md"];
/// Folder levels below the root searched for more `.knowledge` folders
/// (`apps/client/.knowledge` is two).
const MAX_DEPTH: usize = 2;
/// Most files named. A monorepo with a notes folder per package must not turn
/// this into a list.
pub const MAX_FILES: usize = 6;
/// Folders never searched: dependencies, build output, version control.
const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "build",
    "dist",
    "out",
    "vendor",
    "thirdparty",
    "third_party",
    "venv",
    "__pycache__",
];

/// One notes file, as found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteFile {
    /// Relative to the project root, with `/` separators.
    pub path: String,
    pub lines: usize,
}

/// The notes files under `root`: the root's own first, then the others in path
/// order, at most [`MAX_FILES`]. An unreadable folder or file is skipped.
pub fn find(root: &Path) -> Vec<NoteFile> {
    let mut folders = vec![root.join(".knowledge")];
    collect_nested(root, 1, &mut folders);
    let mut found = Vec::new();
    for folder in folders {
        for name in NOTE_FILES {
            let file = folder.join(name);
            let Ok(bytes) = std::fs::read(&file) else {
                continue;
            };
            found.push(NoteFile {
                path: relative(root, &file),
                lines: count_lines(&bytes),
            });
            if found.len() == MAX_FILES {
                return found;
            }
        }
    }
    found
}

/// `.knowledge` folders inside the root's subfolders, down to [`MAX_DEPTH`].
fn collect_nested(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            !name.starts_with('.') && !SKIP_DIRS.contains(&name.as_ref())
        })
        .map(|e| e.path())
        .collect();
    children.sort();
    for child in children {
        let notes = child.join(".knowledge");
        if notes.is_dir() {
            out.push(notes);
        }
        collect_nested(&child, depth + 1, out);
    }
}

fn count_lines(bytes: &[u8]) -> usize {
    let newlines = bytes.iter().filter(|b| **b == b'\n').count();
    match bytes.last() {
        None => 0,
        Some(b'\n') => newlines,
        Some(_) => newlines + 1,
    }
}

fn relative(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/")
}

/// `4583` → `4,583`.
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The `<project_notes>` block, or `None` when the project has no notes.
pub fn render(root: &Path) -> Option<String> {
    let files = find(root);
    if files.is_empty() {
        return None;
    }
    let mut block = String::from(
        "<project_notes>\nThis project's notes files, with their size when this conversation started:\n",
    );
    for file in &files {
        let unit = if file.lines == 1 { "line" } else { "lines" };
        block.push_str(&format!("{}: {} {unit}\n", file.path, grouped(file.lines)));
    }
    block.push_str("</project_notes>");
    Some(block)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, rel: &str, body: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    #[test]
    fn names_each_notes_file_with_its_line_count_root_first() {
        let dir = tempfile::tempdir().unwrap();
        let body: String = (0..4583).map(|i| format!("line {i}\n")).collect();
        write(dir.path(), ".knowledge/knowledge.md", &body);
        write(dir.path(), ".knowledge/lesson.md", "one\ntwo");
        write(dir.path(), "apps/client/.knowledge/knowledge.md", "a\n");
        write(dir.path(), ".knowledge/POINT-ME.md", "not a notes file\n");

        assert_eq!(
            render(dir.path()).unwrap(),
            "<project_notes>\nThis project's notes files, with their size when this conversation \
             started:\n.knowledge/knowledge.md: 4,583 lines\n.knowledge/lesson.md: 2 lines\n\
             apps/client/.knowledge/knowledge.md: 1 line\n</project_notes>"
        );
    }

    #[test]
    fn a_project_without_notes_adds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "src/main.rs", "fn main() {}\n");
        assert_eq!(render(dir.path()), None);
    }

    #[test]
    fn dependencies_and_deep_folders_are_not_searched() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "node_modules/pkg/.knowledge/knowledge.md", "x\n");
        write(dir.path(), "a/b/c/.knowledge/knowledge.md", "x\n");
        write(dir.path(), "a/b/.knowledge/lesson.md", "x\n");
        let paths: Vec<String> = find(dir.path()).into_iter().map(|f| f.path).collect();
        assert_eq!(paths, ["a/b/.knowledge/lesson.md"]);
    }

    #[test]
    fn a_monorepo_is_capped() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..10 {
            write(dir.path(), &format!("pkg{i}/.knowledge/knowledge.md"), "x\n");
        }
        assert_eq!(find(dir.path()).len(), MAX_FILES);
    }

    #[test]
    fn line_counts_match_what_an_editor_shows() {
        assert_eq!(count_lines(b""), 0);
        assert_eq!(count_lines(b"a"), 1);
        assert_eq!(count_lines(b"a\n"), 1);
        assert_eq!(count_lines(b"a\r\nb\r\n"), 2);
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(1234567), "1,234,567");
    }
}
