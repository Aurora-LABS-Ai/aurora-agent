//! A call whose arguments are still being written. They are JSON that stops
//! anywhere, so until 2027-01-02 an opened "Write" showed the raw request and
//! never the file. Here the file, or the edit, is read as far as it has come.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::str::Chars;

use serde_json::Value;

use super::edit::{changes, Change};
use super::json;
use crate::diff::{ComingDiff, FileDiff};
use crate::work_log::model::Call;

/// The arguments so far, with what is still open closed: a value that is being
/// written ends where it stops, a name without its value is left out. `None`
/// when nothing is open, or nothing can be read.
pub(super) fn so_far(args: &str) -> Option<Value> {
    let mut out = String::with_capacity(args.len() + 8);
    // What closes each open object and list.
    let mut open: Vec<char> = Vec::new();
    // `out` up to here holds only whole values.
    let mut whole = 0;
    // The next string is a name, not a value.
    let mut name = false;
    let mut chars = args.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push('"');
                let ended = string(&mut chars, &mut out);
                if !name {
                    if !ended {
                        out.push('"');
                    }
                    whole = out.len();
                }
            }
            '{' | '[' => {
                out.push(c);
                whole = out.len();
                name = c == '{';
                open.push(if name { '}' } else { ']' });
            }
            '}' | ']' => {
                out.push(c);
                whole = out.len();
                name = false;
                open.pop();
            }
            // A number is only known to be whole by what follows it.
            ',' => {
                whole = out.len();
                out.push(c);
                name = open.last() == Some(&'}');
            }
            ':' => {
                out.push(c);
                name = false;
            }
            _ => out.push(c),
        }
    }
    if open.is_empty() {
        return None;
    }
    out.truncate(whole);
    out.extend(open.iter().rev());
    serde_json::from_str(&out).ok()
}

/// Copies a string up to its closing quote; `false` when the text stops first.
/// What JSON would refuse in it is written so that it is read: the engine
/// repairs the same slips (`C:\Users`, a real line break) before it runs a call.
fn string(chars: &mut Chars<'_>, out: &mut String) -> bool {
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push('"');
                return true;
            }
            '\\' => match chars.next() {
                None => return false,
                Some('u') => match unicode(chars) {
                    Some(letter) => out.push_str(&letter),
                    None => return false,
                },
                Some(c @ ('"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't')) => out.extend(['\\', c]),
                Some(other) => out.extend(['\\', '\\', other]),
            },
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    false
}

/// What stands after `\u`, both halves of a pair. `None` while it is arriving.
fn unicode(chars: &mut Chars<'_>) -> Option<String> {
    let digits = |text: &str| u32::from_str_radix(text.get(..4)?, 16).ok();
    let rest = chars.as_str();
    if rest.chars().take(4).count() < 4 {
        return None;
    }
    let Some(first) = digits(rest) else {
        return Some("\\\\u".into());
    };
    *chars = rest[4..].chars();
    let kept = match first {
        0xd800..0xdc00 => {
            let rest = chars.as_str();
            let begun = rest.get(..rest.len().min(2)).is_some_and(|rest| "\\u".starts_with(rest));
            if rest.len() < 6 && begun {
                return None;
            }
            let second = rest.strip_prefix("\\u").and_then(digits);
            second.filter(|second| (0xdc00..0xe000).contains(second)).map(|second| {
                *chars = rest[6..].chars();
                format!("\\u{first:04x}\\u{second:04x}")
            })
        }
        0xdc00..0xe000 => None,
        _ => Some(format!("\\u{first:04x}")),
    };
    Some(kept.unwrap_or_else(|| "\u{fffd}".into()))
}

/// One call while it is written.
#[derive(Default)]
struct Coming {
    /// How much of the arguments has been read.
    read: Option<usize>,
    /// The arguments are whole after all.
    ended: bool,
    /// The edits before the one being written, as what they change.
    before: Vec<Rc<FileDiff>>,
    last: ComingDiff,
    files: Files,
}

type Files = Rc<Vec<Rc<FileDiff>>>;

impl Coming {
    fn read(&mut self, args: &str) {
        self.read = Some(args.len());
        self.ended = json(Some(args)).is_some();
        // What cannot be read leaves what was there.
        let Some(found) = so_far(args).filter(|_| !self.ended) else {
            return;
        };
        let found = changes(&found);
        let Some((last, before)) = found.split_last() else {
            return;
        };
        if before.len() != self.before.len() {
            self.before = before.iter().map(|change| Rc::new(change.diff())).collect();
            self.last = ComingDiff::default();
        }
        let Change { path, old, new } = last;
        let last = self.last.read(path, old, new.unwrap_or_default());
        self.files = Rc::new(self.before.iter().cloned().chain([Rc::new(last)]).collect());
    }
}

/// More calls than are ever written at once.
const KEPT: usize = 8;

thread_local! {
    static COMING: RefCell<HashMap<String, Coming>> = RefCell::default();
}

/// The files of a call that is still being written, empty before its first
/// letter. `None` once it is whole: then it is read as any other.
pub(super) fn files(call: &Call) -> Option<Files> {
    COMING.with(|coming| {
        if call.args_complete || call.result.is_some() {
            return None;
        }
        let mut coming = coming.borrow_mut();
        if coming.len() >= KEPT && !coming.contains_key(&call.id) {
            coming.clear();
        }
        let one = coming.entry(call.id.clone()).or_default();
        if one.read != Some(call.args.len()) {
            one.read(&call.args);
        }
        (!one.ended).then(|| one.files.clone())
    })
}

/// A change that is whole. A new file that was watched as it was written is not
/// read again from its start.
pub(super) fn finished(id: &str, change: &Change<'_>) -> FileDiff {
    let watched = COMING.with(|coming| {
        let mut coming = coming.borrow_mut();
        let one = coming.get_mut(id).filter(|_| change.old.is_empty())?;
        Some(one.last.read(change.path, "", change.new?))
    });
    watched.unwrap_or_else(|| change.diff())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn arguments_are_read_wherever_they_stop() {
        let whole = r#"{"affected_paths":["a\\b.py"],"n":12,"on":true,"path":"a.py","content":"x = \"é\"\n\u00e9\ud83d\ude00\ty"}"#;
        for (at, _) in whole.char_indices().skip(1) {
            let found = so_far(&whole[..at]).unwrap_or_else(|| panic!("{}", &whole[..at]));
            assert!(found.is_object(), "{}", &whole[..at]);
        }
        assert_eq!(so_far(whole), None, "nothing is open");
        assert_eq!(so_far(""), None);
        // Never half a name, half a number or half a letter.
        assert_eq!(so_far(r#"{"path":"a","cont"#), Some(json!({"path": "a"})));
        assert_eq!(so_far(r#"{"path":"a","n":1"#), Some(json!({"path": "a"})));
        assert_eq!(so_far(r#"{"content":"a\u00e"#), Some(json!({"content": "a"})));
        assert_eq!(so_far(r#"{"content":"a\ud83d\ud"#), Some(json!({"content": "a"})));
        assert_eq!(so_far(r#"{"edits":[{"old_string":"a"},{"#), Some(json!({"edits": [{"old_string": "a"}, {}]})));
    }

    #[test]
    fn what_json_refuses_is_still_shown() {
        assert_eq!(so_far(r#"{"path":"C:\Users\x","content":"a"#), Some(json!({"path": "C:\\Users\\x", "content": "a"})));
        assert_eq!(so_far("{\"content\":\"one\ntwo"), Some(json!({"content": "one\ntwo"})));
        assert_eq!(so_far(r#"{"content":"\ud83dx \uzzzz"#), Some(json!({"content": "\u{fffd}x \\uzzzz"})));
    }

    fn shown(args: &str) -> Option<Vec<(String, usize, usize)>> {
        let call = Call {
            id: "w".into(),
            args: args.into(),
            running: true,
            ..Call::default()
        };
        let files = files(&call)?;
        Some(files.iter().map(|file| (file.path.clone(), file.added, file.removed)).collect())
    }

    /// His picture of 2027-01-02: the path had come, the content had not.
    #[test]
    fn a_file_is_shown_line_by_line_as_it_is_written() {
        let write = r#"{"affected_paths": ["s/a.py"], "path": "s/a.py""#;
        assert_eq!(shown(write), Some(vec![]), "nothing written yet, and no raw request");
        assert_eq!(shown(&format!("{write}, \"content\": \"one\\ntw")), Some(vec![("s/a.py".into(), 2, 0)]));
        assert_eq!(shown(&format!("{write}, \"content\": \"one\\ntwo\\nthree")), Some(vec![("s/a.py".into(), 3, 0)]));
        assert_eq!(shown(&format!("{write}, \"content\": \"one\"}}")), None, "whole: read as any other");
    }

    #[test]
    fn of_several_edits_the_finished_ones_are_what_they_change() {
        let first = r#"{"edits":[{"path":"a.rs","old_string":"one\ntwo","new_string":"one\n2"}"#;
        let second = format!(r#"{first},{{"path":"b.rs","old_string":"x\ny","new_string":"x\nz"#);
        // Not matched while it is written; its own lines only once it is whole.
        assert_eq!(shown(first), Some(vec![("a.rs".into(), 2, 2)]));
        assert_eq!(shown(&second), Some(vec![("a.rs".into(), 1, 1), ("b.rs".into(), 2, 2)]));
    }
}
