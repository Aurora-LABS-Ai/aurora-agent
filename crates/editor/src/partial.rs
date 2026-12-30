//! What a file edit will look like, read from tool arguments that are still
//! being written. Port of `bridge/live-file-preview.ts` and its helpers.

use serde_json::Value;

/// A string field of JSON that may stop anywhere: the value so far, and
/// whether its closing quote has arrived.
pub fn string_field(raw: &str, field: &str) -> Option<(String, bool)> {
    let mut at = 0;
    let quoted = format!("\"{field}\"");
    let start = loop {
        let found = at + raw[at..].find(&quoted)?;
        at = found + quoted.len();
        let rest = raw[at..].trim_start();
        if let Some(rest) = rest.strip_prefix(':') {
            if let Some(value) = rest.trim_start().strip_prefix('"') {
                break raw.len() - value.len();
            }
        }
    };
    let mut value = String::new();
    let mut chars = raw[start..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some((value, true)),
            '\\' => match chars.next() {
                None => break,
                Some('n') => value.push('\n'),
                Some('t') => value.push('\t'),
                Some('r') => value.push('\r'),
                Some('b') => value.push('\u{8}'),
                Some('f') => value.push('\u{c}'),
                Some('u') => match unicode(&mut chars) {
                    Some(c) => value.push(c),
                    None => break,
                },
                Some(other) => value.push(other),
            },
            _ => value.push(c),
        }
    }
    Some((value, false))
}

/// The character after `\u`, joining a surrogate pair. `None` while the digits
/// are still arriving.
fn unicode(chars: &mut std::str::Chars<'_>) -> Option<char> {
    let four = |chars: &mut std::str::Chars<'_>| {
        let digits: String = chars.take(4).collect();
        (digits.len() == 4)
            .then(|| u32::from_str_radix(&digits, 16).ok())
            .flatten()
    };
    let first = four(chars)?;
    if !(0xd800..0xdc00).contains(&first) {
        return Some(char::from_u32(first).unwrap_or('\u{fffd}'));
    }
    if (chars.next()?, chars.next()?) != ('\\', 'u') {
        return None;
    }
    let second = four(chars)?;
    char::from_u32(0x10000 + ((first - 0xd800) << 10) + (second.wrapping_sub(0xdc00) & 0x3ff))
}

/// The path a `file_write` or `file_edit` names, once it is complete.
pub fn path(arguments: &str) -> Option<String> {
    let (path, complete) = string_field(arguments, "path")?;
    (complete && !path.trim().is_empty()).then_some(path)
}

/// The file's text as it will be, as far as the arguments say. `original` is
/// the text now, with `\n` line endings. `None` when nothing can be shown yet.
pub fn result(tool: &str, arguments: &str, original: &str) -> Option<String> {
    let lf = |text: String| text.replace("\r\n", "\n");
    match tool {
        "file_write" => string_field(arguments, "content").map(|(content, _)| lf(content)),
        "file_edit" => {
            let whole = serde_json::from_str::<Value>(arguments).ok();
            if let Some(edits) = whole.as_ref().and_then(|v| v.get("edits")?.as_array()) {
                // Edits for other files are not this document's.
                let top = whole.as_ref().and_then(|v| v.get("path")?.as_str());
                let mut text = original.to_string();
                for edit in edits {
                    let own = edit.get("path").and_then(Value::as_str);
                    if own.is_some() && own != top {
                        continue;
                    }
                    let old = lf(edit.get("old_string")?.as_str()?.to_string());
                    let new = lf(edit.get("new_string")?.as_str()?.to_string());
                    let all = edit.get("replace_all").and_then(Value::as_bool);
                    text = replaced(&text, &old, &new, all == Some(true))?;
                }
                return Some(text);
            }
            let (old, complete) = string_field(arguments, "old_string")?;
            if !complete {
                return None;
            }
            let (new, _) = string_field(arguments, "new_string")?;
            let all = whole
                .as_ref()
                .and_then(|v| v.get("replace_all")?.as_bool())
                == Some(true);
            replaced(original, &lf(old), &lf(new), all)
        }
        _ => None,
    }
}

/// The edit the tool would make: the old text must be there, and only once
/// unless all are asked for.
fn replaced(text: &str, old: &str, new: &str, all: bool) -> Option<String> {
    let count = if old.is_empty() {
        0
    } else {
        text.matches(old).count()
    };
    (count == 1 || (all && count > 1)).then(|| text.replace(old, new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_is_read_while_it_is_still_being_written() {
        let raw = r#"{"path":"src\\a.rs","content":"one\ntwo \"q\" \u00e9 \ud83d\ude00 \u00"#;
        assert_eq!(string_field(raw, "path"), Some(("src\\a.rs".into(), true)));
        assert_eq!(
            string_field(raw, "content"),
            Some(("one\ntwo \"q\" \u{e9} \u{1f600} ".into(), false))
        );
        assert_eq!(string_field(raw, "old_string"), None);
        assert_eq!(path(r#"{"path":"a"#), None);
    }

    #[test]
    fn a_write_and_an_edit_become_the_coming_text() {
        let now = "a\nb\nb\n";
        let write = r#"{"path":"x","content":"new\r\ntex"#;
        assert_eq!(result("file_write", write, now), Some("new\ntex".into()));
        let edit = r#"{"path":"x","old_string":"a","new_string":"A"#;
        assert_eq!(result("file_edit", edit, now), Some("A\nb\nb\n".into()));
        let twice = r#"{"path":"x","old_string":"b","new_string":"B""#;
        assert_eq!(result("file_edit", twice, now), None, "not unique");
        let all = r#"{"path":"x","old_string":"b","new_string":"B","replace_all":true}"#;
        assert_eq!(result("file_edit", all, now), Some("a\nB\nB\n".into()));
        let many = r#"{"path":"x","edits":[{"old_string":"a","new_string":"1"},{"path":"y","old_string":"zz","new_string":"2"}]}"#;
        assert_eq!(result("file_edit", many, now), Some("1\nb\nb\n".into()));
        assert_eq!(result("file_read", edit, now), None);
    }
}
