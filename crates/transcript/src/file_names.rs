//! A file named in a reply opens on a click, as a link would: `src/main.rs`
//! written as code becomes a link to it, when there is such a file in the
//! chat's project. Any other code stays the words it is.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use aurora_ui::{link_target, LinkTarget};
use gpui_kit::{App, Global};

/// Longer than this, it is not a name.
const MOST: usize = 260;

/// What is known about names, so that a reply drawn again asks the disk nothing.
#[derive(Default)]
struct Names {
    /// The files each chat's calls named, newest first.
    touched: HashMap<String, Vec<String>>,
    /// Chat and name to the file's place in the project.
    known: HashMap<(String, String), Option<String>>,
    /// Where `known` was looked up: another project makes it worthless.
    root: HashMap<String, PathBuf>,
    /// Grows when an answer may have changed.
    stamp: u64,
}

impl Global for Names {}

/// The files `chat`'s calls read or changed, newest first: a reply often calls
/// one by its last part only. A file made since is found from then on.
pub fn set_chat_files(cx: &mut App, chat: &str, files: Vec<String>) {
    let names = cx.default_global::<Names>();
    if names.touched.get(chat) == Some(&files) {
        return;
    }
    names.touched.insert(chat.to_string(), files);
    names.known.retain(|(of, _), _| of != chat);
    names.stamp += 1;
}

/// Changes when the same words may have other links than before.
pub(crate) fn stamp(cx: &App) -> u64 {
    cx.try_global::<Names>().map_or(0, |names| names.stamp)
}

/// The link for a name written as code in `chat`: its place in the project.
pub(crate) fn file_of(chat: &str, written: &str, cx: &mut App) -> Option<String> {
    if !may_be_file(written) {
        return None;
    }
    let root = crate::links::project_of(cx, chat).or_else(|| aurora_ui::link_project(cx))?;
    let names = cx.default_global::<Names>();
    if names.root.get(chat) != Some(&root) {
        names.root.insert(chat.to_string(), root.clone());
        names.known.retain(|(of, _), _| of != chat);
    }
    let key = (chat.to_string(), written.to_string());
    if let Some(known) = names.known.get(&key) {
        return known.clone();
    }
    let none = Vec::new();
    let found = find(written, &root, names.touched.get(chat).unwrap_or(&none));
    names.known.insert(key, found.clone());
    found
}

/// Has the shape of a file's name or path: no spaces, and an ending.
fn may_be_file(written: &str) -> bool {
    let last = written.rsplit(['/', '\\']).next().unwrap_or_default();
    written.len() <= MOST
        && !written.contains(|c: char| c.is_whitespace() || "<>|\"*?`(){}=,;".contains(c))
        && !written.contains("://")
        && last.trim_start_matches('.').contains('.')
            | (last.starts_with('.') && last.len() > 1)
            | (written.contains('/') && !last.is_empty())
}

/// `:12`, `:12:4`, `:12-40` and `#L12` name a place in the file.
fn without_place(written: &str) -> &str {
    let mut path = written.split('#').next().unwrap_or_default();
    while let Some((before, place)) = path.rsplit_once(':') {
        let numbers = !place.is_empty() && place.bytes().all(|b| b.is_ascii_digit() || b == b'-');
        if !numbers || before.len() < 2 {
            break;
        }
        path = before;
    }
    path
}

fn find(written: &str, root: &Path, touched: &[String]) -> Option<String> {
    let path = without_place(written).replace('\\', "/");
    let path = path.strip_prefix("./").unwrap_or(&path);
    if let Some(found) = in_project(path, root) {
        return Some(found);
    }
    // The end of one file's path that this chat worked on, and of only one.
    let tail = format!("/{}", path.trim_start_matches('/').to_lowercase());
    let mut found: Option<String> = None;
    for file in touched {
        let file = file.replace('\\', "/");
        if !format!("/{}", file.to_lowercase()).ends_with(&tail) {
            continue;
        }
        let Some(place) = in_project(&file, root) else { continue };
        match &found {
            Some(other) if !other.eq_ignore_ascii_case(&place) => return None,
            _ => found = Some(place),
        }
    }
    found
}

/// Judged by the rules every link is judged by, then said from the project's
/// folder, so that one file has one name.
fn in_project(path: &str, root: &Path) -> Option<String> {
    let LinkTarget::File(file) = link_target(&path.replace('%', "%25"), None, Some(root)) else {
        return None;
    };
    let file = file.to_string_lossy().replace('\\', "/");
    let root = root.to_string_lossy().replace('\\', "/");
    let root = root.trim_end_matches('/');
    let inside = file
        .get(..root.len())
        .filter(|start| start.eq_ignore_ascii_case(root))
        .map_or(file.as_str(), |_| file[root.len()..].trim_start_matches('/'));
    Some(inside.replace('%', "%25").replace(' ', "%20").replace('(', "%28").replace(')', "%29"))
}

/// `source` with a link around each code span `file_of` knows. `None` when
/// there is none, which is most replies.
pub(crate) fn linked(source: &str, mut file_of: impl FnMut(&str) -> Option<String>) -> Option<String> {
    let mut out = String::new();
    let mut kept = 0;
    // The open fence, as its mark and length.
    let mut fence: Option<(u8, usize)> = None;
    let mut in_list = false;
    let mut at = 0;
    for line in source.split_inclusive('\n') {
        let (start, words) = (at, line.trim_start());
        at += line.len();
        let mark = words.bytes().next().filter(|b| matches!(b, b'`' | b'~'));
        let run = mark.map_or(0, |mark| words.bytes().take_while(|b| *b == mark).count());
        if let Some((open, long)) = fence {
            if mark == Some(open) && run >= long && words[run..].trim().is_empty() {
                fence = None;
            }
            continue;
        }
        if let Some(mark) = mark.filter(|mark| run >= 3 && !(*mark == b'`' && words[run..].contains('`'))) {
            fence = Some((mark, run));
            continue;
        }
        if words.trim().is_empty() {
            continue;
        }
        let indent = line.len() - words.len();
        let item = words.starts_with(['-', '*', '+'])
            || words.trim_start_matches(|c: char| c.is_ascii_digit()).starts_with(['.', ')']);
        in_list = item || in_list && indent > 0;
        // Set in by four outside a list, a line is code.
        if (indent >= 4 || line.starts_with('\t')) && !in_list {
            continue;
        }
        let mut from = 0;
        while let Some(open) = line[from..].find('`').map(|i| from + i) {
            let ticks = line[open..].bytes().take_while(|b| *b == b'`').count();
            let inside = open + ticks;
            let close = "`".repeat(ticks);
            // The closing run is exactly as long.
            let end = line[inside..].match_indices(&close).map(|(i, _)| inside + i).find(|end| {
                !line[..*end].ends_with('`') && !line[end + ticks..].starts_with('`')
            });
            let Some(end) = end else {
                from = inside;
                continue;
            };
            let after = end + ticks;
            // Already a link's words.
            let in_link = line[..open].rfind('[').is_some_and(|label| !line[label..open].contains(']'))
                && line[after..].find(']').is_some_and(|label| line[after + label + 1..].starts_with(['(', '[']));
            if !in_link {
                if let Some(file) = file_of(line[inside..end].trim()) {
                    out.push_str(&source[kept..start + open]);
                    out.push_str(&format!("[{}]({file})", &line[open..after]));
                    kept = start + after;
                }
            }
            from = after;
        }
    }
    if kept == 0 {
        return None;
    }
    out.push_str(&source[kept..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("aurora-names-{name}-{}", std::process::id()));
        for file in ["app/src/main/assets/catalog.json", "src/lib.rs", "b/lib.rs", ".env", "My (1).md"] {
            let file = root.join(file);
            std::fs::create_dir_all(file.parent().expect("folder")).expect("folder");
            std::fs::write(file, "x").expect("file");
        }
        root
    }

    #[test]
    fn a_file_is_found_and_other_code_is_not() {
        let root = project("find");
        let full = root.join("src").join("lib.rs").to_string_lossy().into_owned();
        let touched = [full.clone(), "app/src/main/assets/catalog.json".to_string()];
        let find = |written: &str| may_be_file(written).then(|| find(written, &root, &touched)).flatten();
        for written in ["src/lib.rs", "./src/lib.rs", r"src\lib.rs", "src/lib.rs:12", "src/lib.rs:12-40", "src/lib.rs#L3", &full] {
            assert_eq!(find(written).as_deref(), Some("src/lib.rs"), "{written}");
        }
        assert_eq!(find("catalog.json").as_deref(), Some("app/src/main/assets/catalog.json"));
        assert_eq!(find("assets/catalog.json").as_deref(), Some("app/src/main/assets/catalog.json"));
        assert_eq!(find(".env").as_deref(), Some(".env"));
        for written in [
            "why_not", "check_media.data", "active:false", "src", "src/", "../other.rs", "8c34c8308215ef8c.json",
            "(Get-FileHash app/src/main/assets/catalog.json)", "https://x.y/src/lib.rs", "talog.json", "1.0",
        ] {
            assert_eq!(find(written), None, "{written}");
        }
        // Two of that name: neither is guessed.
        let both = ["src/lib.rs".to_string(), "b/lib.rs".to_string()];
        assert_eq!(super::find("lib.rs", &root, &both), None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn only_code_in_running_text_becomes_a_link() {
        let known = |name: &str| (name == "a.rs").then(|| "src/a.rs".to_string());
        let link = |source: &str| linked(source, known);
        assert_eq!(link("See `a.rs` and `b`.").as_deref(), Some("See [`a.rs`](src/a.rs) and `b`."));
        assert_eq!(link("| `a.rs` | x |\n").as_deref(), Some("| [`a.rs`](src/a.rs) | x |\n"));
        assert_eq!(link("- x\n    - `a.rs`").as_deref(), Some("- x\n    - [`a.rs`](src/a.rs)"));
        assert_eq!(link("`` a.rs `` é `a.rs`").as_deref(), Some("[`` a.rs ``](src/a.rs) é [`a.rs`](src/a.rs)"));
        for source in [
            "```\n`a.rs`\n```", "~~~\n`a.rs`", "x\n\n    `a.rs`", "[`a.rs`](https://x.y)", "[see `a.rs` here](b)", "a `a.rs", "a.rs",
        ] {
            assert_eq!(link(source), None, "{source}");
        }
        assert_eq!(link("```\nx\n```\n`a.rs`").as_deref(), Some("```\nx\n```\n[`a.rs`](src/a.rs)"));
    }
}
