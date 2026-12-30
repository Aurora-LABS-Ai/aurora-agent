//! The one way a link leaves the window. A reply, a tool result, a file or a
//! terminal can hold any text as a link, and Windows will start a program for
//! some of it, so nothing but a plain web or mail address is ever handed to it.
//!
//! - `http://`, `https://`, `mailto:` open in the browser;
//! - a file inside the open project is handed to the window, which opens it in
//!   an editor tab; Windows never sees it;
//! - everything else does nothing and says why.

use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use gpui_kit::{AnyView, App, Global, SharedString, Window};

use crate::{toast, Tone};

/// What a link turned out to be.
#[derive(Debug, PartialEq, Eq)]
pub enum LinkTarget {
    Web(String),
    File(PathBuf),
    /// A heading on the same page: nothing to do, nothing to say.
    Anchor,
    Refused(&'static str),
}

const NOT_OPENED: &str = "Link not opened: only web and mail addresses open.";
const ODD: &str = "Link not opened: it is spelled in a way that could mislead.";
const NETWORK: &str = "Link not opened: it points at a network share.";
const OUTSIDE: &str = "Not opened: the file is outside this project.";
const NO_PROJECT: &str = "Not opened: no project is open.";
const NO_FILE: &str = "Not opened: there is no such file in this project.";

#[derive(Default)]
struct Links {
    project: Option<PathBuf>,
    open_file: Option<Rc<dyn Fn(PathBuf, &mut Window, &mut App)>>,
}

impl Global for Links {}

/// The window says which folder is open; file links must lie inside it.
pub fn set_link_project(cx: &mut App, project: Option<PathBuf>) {
    cx.default_global::<Links>().project = project;
}

/// The folder file links are judged against.
pub fn link_project(cx: &App) -> Option<PathBuf> {
    cx.try_global::<Links>()?.project.clone()
}

/// The window's way of opening a file in an editor tab.
pub fn on_open_file(cx: &mut App, open: impl Fn(PathBuf, &mut Window, &mut App) + 'static) {
    cx.default_global::<Links>().open_file = Some(Rc::new(open));
}

/// Follow a link written in a reply or a tool result.
pub fn open_link(href: &str, window: &mut Window, cx: &mut App) {
    open_link_from(None, href, window, cx)
}

/// Follow a link written in a document that sits in `folder`: a relative path
/// is read from there.
pub fn open_link_from(folder: Option<&Path>, href: &str, window: &mut Window, cx: &mut App) {
    let links = cx.default_global::<Links>();
    let (project, open) = (links.project.clone(), links.open_file.clone());
    let reason = match link_target(href, folder, project.as_deref()) {
        LinkTarget::Web(address) => return cx.open_url(&address),
        LinkTarget::Anchor => return,
        LinkTarget::File(path) => match open {
            Some(open) => return open(path, window, cx),
            None => "Not opened: this window cannot open files yet.",
        },
        LinkTarget::Refused(reason) => reason,
    };
    toast(window, cx, Tone::Neutral, reason);
}

/// Whether `path` is a video on this PC. A chat's file names the path, and
/// Windows starts a program as readily as it plays a film, so the name's end
/// decides, never what the chat calls it.
pub fn is_video(path: &Path) -> bool {
    let text = path.to_string_lossy().replace('\\', "/");
    let ending = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    path.is_absolute()
        && !text.starts_with("//")
        && !text.chars().any(hidden)
        && !text.split('/').any(trap)
        && matches!(ending.as_deref(), Some("mp4" | "webm" | "mov" | "mkv" | "m4v"))
        && path.is_file()
}

/// Play a video in the person's own player.
pub fn open_video(path: &Path, window: &mut Window, cx: &mut App) {
    if is_video(path) {
        cx.open_with_system(path);
    } else {
        toast(window, cx, Tone::Neutral, "Not opened: there is no video file at this place.");
    }
}

/// The tooltip of a link: where a click really goes, whatever its words say.
/// For `TextView::link_tooltip`.
pub fn link_hint(href: &SharedString, window: &mut Window, cx: &mut App) -> AnyView {
    let project = cx.default_global::<Links>().project.clone();
    crate::tooltip_view(hint_words(href, project.as_deref()).into(), window, cx)
}

/// The most of an address a tooltip shows.
const HINT_CHARS: usize = 200;

fn hint_words(href: &str, project: Option<&Path>) -> String {
    // Nothing that reorders or hides text may reach the person either.
    let mut shown: String = href.chars().filter(|c| !hidden(*c)).take(HINT_CHARS).collect();
    if href.chars().count() > HINT_CHARS {
        shown.push('\u{2026}');
    }
    match link_target(href, None, project) {
        LinkTarget::Web(address) => match address.split_once("://") {
            Some((_, rest)) => {
                let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
                format!("{host}  \u{00b7}  {shown}")
            }
            None => shown,
        },
        LinkTarget::File(path) => format!("File in this project: {}", path.display()),
        LinkTarget::Anchor => shown,
        LinkTarget::Refused(reason) => format!("{reason}  \u{00b7}  {shown}"),
    }
}

/// What `href` is, decided without opening anything.
pub fn link_target(href: &str, folder: Option<&Path>, project: Option<&Path>) -> LinkTarget {
    use LinkTarget::Refused;
    if href.is_empty() {
        return LinkTarget::Anchor;
    }
    if href.trim() != href || href.chars().any(hidden) {
        return Refused(ODD);
    }
    if href.starts_with('#') {
        return LinkTarget::Anchor;
    }
    if href.starts_with("http://") || href.starts_with("https://") {
        return web(href);
    }
    if let Some(rest) = href.strip_prefix("mailto:") {
        return mail(href, rest);
    }
    // Anything else can only be a path. Decode first and judge what comes out,
    // so a percent code cannot hide a scheme or a share.
    let written = href.split(['?', '#']).next().unwrap_or_default();
    let Some(path) = decode(written) else {
        return Refused(ODD);
    };
    let path = without_line_number(&path);
    if path.is_empty() || path.trim() != path || path.chars().any(hidden) {
        return Refused(ODD);
    }
    let slashed = path.replace('\\', "/");
    if slashed.starts_with("//") {
        return Refused(NETWORK);
    }
    let bytes = slashed.as_bytes();
    let drive = bytes.len() > 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'/';
    // A colon anywhere else is a scheme (`file:`, `data:`) or a hidden stream.
    if slashed[if drive { 2 } else { 0 }..].contains(':') {
        return Refused(NOT_OPENED);
    }
    if slashed.split('/').skip(usize::from(drive)).any(trap) {
        return Refused(ODD);
    }
    let Some(project) = project else {
        return Refused(NO_PROJECT);
    };
    let full = if drive {
        PathBuf::from(&slashed)
    } else if let Some(from_root) = slashed.strip_prefix('/') {
        project.join(from_root)
    } else {
        folder.unwrap_or(project).join(&slashed)
    };
    let full = tidy(&full);
    if !inside(&full, &tidy(project)) {
        return Refused(OUTSIDE);
    }
    if !full.is_file() {
        return Refused(NO_FILE);
    }
    // A link inside the project may still lead out of it.
    match (full.canonicalize(), project.canonicalize()) {
        (Ok(real), Ok(root)) if inside(&real, &root) => LinkTarget::File(full),
        _ => Refused(OUTSIDE),
    }
}

/// Control characters and the invisible marks that reorder or hide text.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// Characters no address needs and a shell can read as its own.
fn breaks_out(href: &str) -> bool {
    href.chars()
        .any(|c| c.is_whitespace() || matches!(c, '"' | '<' | '>' | '|' | '^' | '`' | '\\'))
}

fn web(href: &str) -> LinkTarget {
    let after = href.split_once("://").map_or("", |(_, rest)| rest);
    let host = after.split(['/', '?', '#']).next().unwrap_or_default();
    let plain = host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '[' | ']'));
    if breaks_out(href) || host.is_empty() || !plain {
        LinkTarget::Refused(ODD)
    } else {
        LinkTarget::Web(href.to_string())
    }
}

fn mail(href: &str, rest: &str) -> LinkTarget {
    let attaches = decode(rest).is_none_or(|all| all.to_ascii_lowercase().contains("attach"));
    if breaks_out(href) || !rest.contains('@') || rest.starts_with('/') || attaches {
        LinkTarget::Refused(ODD)
    } else {
        LinkTarget::Web(href.to_string())
    }
}

/// `%20` and its kind, once. `None` for bytes that are not text.
fn decode(written: &str) -> Option<String> {
    let bytes = written.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |i: usize| bytes.get(i).and_then(|b| (*b as char).to_digit(16));
        match (bytes[at], hex(at + 1), hex(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            (byte, ..) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// `src/main.rs:12` and `:12:4` name the file.
fn without_line_number(path: &str) -> &str {
    let mut path = path;
    for _ in 0..2 {
        match path.rsplit_once(':') {
            Some((before, line)) if !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit()) => {
                path = before;
            }
            _ => break,
        }
    }
    path
}

/// A name Windows reads as something else: a device, or one it trims.
fn trap(part: &str) -> bool {
    if part == "." || part == ".." {
        return false;
    }
    let stem = part.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numbered = |name: &str| {
        stem.strip_prefix(name)
            .is_some_and(|n| n.len() == 1 && n.bytes().all(|b| b.is_ascii_digit()))
    };
    part.ends_with('.')
        || part.ends_with(' ')
        || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || numbered("COM")
        || numbered("LPT")
}

/// `.` and `..` folded away, without asking the disk.
fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Whole folder names, ignoring case as Windows does.
fn inside(path: &Path, root: &Path) -> bool {
    let low = |p: &Path| {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
    };
    low(path).starts_with(&low(root))
}

#[cfg(test)]
mod tests {
    use super::hint_words;

    #[test]
    fn a_tooltip_names_the_real_host_first() {
        let words = hint_words("https://evil.example/login?to=bank.example", None);
        assert!(words.starts_with("evil.example "), "{words}");
        assert!(hint_words("file:///C:/x.exe", None).contains("not opened"));
        assert!(!hint_words("https://a.example/\u{202e}x", None).contains('\u{202e}'));
    }
}
