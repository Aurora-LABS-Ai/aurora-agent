//! What a skill says it is for, read whole.
//!
//! The engine's small reader takes one line per field, as today's window does,
//! so a description written over several lines came out as its marker alone
//! (`>-`). Its answer is part of the instructions both windows send and stays as
//! it is; what a person reads in a list is read here.

/// The description in a `SKILL.md`, when it goes over more than one line.
/// `None`: it is one line or missing, and the engine's own answer holds.
pub fn long_description(document: &str) -> Option<String> {
    let head = document.strip_prefix('\u{feff}').unwrap_or(document).strip_prefix("---")?;
    let head = &head[..head.find("\n---")?];
    let mut lines = head.lines().skip_while(|line| !line.starts_with("description:"));
    let first = lines.next()?.strip_prefix("description:")?.trim();
    // What belongs to the field is set in; an empty line inside it too.
    let mut rest: Vec<&str> = lines
        .take_while(|line| line.trim().is_empty() || line.starts_with([' ', '\t']))
        .map(str::trim)
        .collect();
    while rest.last().is_some_and(|line| line.is_empty()) {
        rest.pop();
    }
    if rest.is_empty() {
        return None;
    }
    // `>` and `|` say how lines are joined, with an optional `+`, `-` or depth.
    let marker = first.starts_with(['>', '|'])
        && first[1..].chars().all(|c| matches!(c, '+' | '-') || c.is_ascii_digit());
    let mut words: Vec<&str> = Vec::new();
    if !marker && !first.is_empty() {
        words.push(first);
    }
    // One paragraph for a list: the breaks are the file's, not the reader's.
    words.extend(rest.into_iter().filter(|line| !line.is_empty()));
    let text = words.join(" ");
    let text = if marker { text.as_str() } else { unquoted(&text) };
    (!text.is_empty()).then(|| text.to_string())
}

fn unquoted(text: &str) -> &str {
    ['"', '\'']
        .into_iter()
        .find_map(|quote| text.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::long_description as read;

    #[test]
    fn a_description_over_several_lines_is_read_whole() {
        for marker in [">-", ">", "|", "|2-"] {
            let file = format!("---\nname: aws-iam\ndescription: {marker}\n  Verified corrections\n  for IAM.\n\n  Use it often.\nversion: 1\n---\nBody");
            assert_eq!(read(&file).as_deref(), Some("Verified corrections for IAM. Use it often."), "{marker}");
        }
        assert_eq!(read("---\r\ndescription: >-\r\n  One\r\n  two.\r\n---\r\nB").as_deref(), Some("One two."));
        assert_eq!(read("---\ndescription: \"Starts here\n  and ends.\"\n---\nB").as_deref(), Some("Starts here and ends."));
        assert_eq!(read("---\ndescription:\n  Below.\n---\nB").as_deref(), Some("Below."));
    }

    #[test]
    fn one_line_or_none_is_left_to_the_engine() {
        for file in ["---\ndescription: Tidy.\ntriggers:\n  - tidy\n---\nB", "---\nname: x\n---\nB", "# No front matter", "---\ndescription: >-\n---\nB"] {
            assert_eq!(read(file), None, "{file}");
        }
    }
}
