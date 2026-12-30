//! The line, field and colour-tag rules every layout shares (today's
//! `fields.ts`, `tone.ts` and `inlineRuns`).

/// The most items a single-block layout keeps.
pub const MAX_ITEMS: usize = 12;

/// What a value means. The window paints it from the theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Good,
    Warn,
    Bad,
    Info,
    Muted,
}

/// The tone a word names, or nothing: `[optional]` and `[0]` stay text.
pub fn read_tone(word: &str) -> Option<Tone> {
    Some(match word.trim().to_lowercase().as_str() {
        "good" | "green" | "ok" | "success" | "pass" => Tone::Good,
        "warn" | "warning" | "amber" | "yellow" | "orange" | "medium" | "caution" => Tone::Warn,
        "bad" | "red" | "danger" | "critical" | "high" | "error" | "fail" => Tone::Bad,
        "info" | "blue" => Tone::Info,
        "muted" | "grey" | "gray" | "low" => Tone::Muted,
        _ => return None,
    })
}

/// A field that ends in a tone tag: the text without it, and the tone.
pub fn split_tone(field: &str) -> (&str, Option<Tone>) {
    let tagged = field
        .trim_end()
        .strip_suffix(']')
        .and_then(|rest| rest.rsplit_once('['))
        .filter(|(_, word)| !word.is_empty() && word.bytes().all(|b| b.is_ascii_alphabetic()))
        .and_then(|(text, word)| Some((text.trim_end(), read_tone(word)?)));
    match tagged {
        Some((text, tone)) => (text, Some(tone)),
        None => (field, None),
    }
}

/// `[bad: text]` at the start of `rest`: the word, the text, and its length.
fn tone_span(rest: &str) -> Option<(&str, &str, usize)> {
    let inside = rest.strip_prefix('[')?;
    let colon = inside.find(|c: char| !c.is_ascii_alphabetic())?;
    if colon == 0 || !inside[colon..].starts_with(':') {
        return None;
    }
    let after = &inside[colon + 1..];
    let close = after.find(']')?;
    let content = after[..close].trim_start();
    // The content is at least one character and stays on one line.
    if close == 0 || content.contains('\n') {
        return None;
    }
    Some((&inside[..colon], content, 1 + colon + 1 + close + 1))
}

/// `[bad: 3 critical]` spans in a stretch of text. Other brackets are text.
pub fn tone_runs(text: &str) -> Vec<(String, Option<Tone>)> {
    let mut runs = Vec::new();
    let (mut at, mut from) = (0, 0);
    while let Some(open) = text[from..].find('[').map(|o| o + from) {
        let Some((word, content, len)) = tone_span(&text[open..]) else {
            from = open + 1;
            continue;
        };
        from = open + len;
        let Some(tone) = read_tone(word) else {
            continue;
        };
        if open > at {
            runs.push((text[at..open].to_string(), None));
        }
        runs.push((content.trim().to_string(), Some(tone)));
        at = open + len;
    }
    if at < text.len() {
        runs.push((text[at..].to_string(), None));
    }
    runs
}

/// A run of a field: words or `code`, and the colour it carries.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub code: bool,
    pub text: String,
    pub tone: Option<Tone>,
}

/// `code` spans and tones in a field. An unclosed backtick is text, and code
/// is never searched for tags.
pub fn inline_runs(text: &str) -> Vec<Run> {
    let (mut rest, whole) = split_tone(text);
    let mut runs = Vec::new();
    let plain = |stretch: &str, runs: &mut Vec<Run>| {
        for (text, tone) in tone_runs(stretch) {
            runs.push(Run {
                code: false,
                text,
                tone: tone.or(whole),
            });
        }
    };
    while let Some(open) = rest.find('`') {
        let Some(close) = rest[open + 1..].find('`').map(|c| c + open + 1) else {
            break;
        };
        if open > 0 {
            plain(&rest[..open], &mut runs);
        }
        runs.push(Run {
            code: true,
            text: rest[open + 1..close].to_string(),
            tone: whole,
        });
        rest = &rest[close + 1..];
    }
    if !rest.is_empty() {
        plain(rest, &mut runs);
    }
    runs
}

fn split(line: &str, double: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut field = String::new();
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'|') {
            chars.next();
            // Flow fields are split a second time on single pipes.
            field.push_str(if double { "\\|" } else { "|" });
            continue;
        }
        if ch == '|' {
            if double {
                if chars.peek() != Some(&'|') {
                    field.push(ch);
                    continue;
                }
                chars.next();
            }
            out.push(field.trim().to_string());
            field.clear();
            continue;
        }
        field.push(ch);
    }
    out.push(field.trim().to_string());
    // A closing pipe, the Markdown table habit, is not one more column.
    if out.len() > 1 && out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

/// Fields between unescaped `|`, empty ones kept.
pub fn split_fields(line: &str) -> Vec<String> {
    split(line, false)
}

/// Side-by-side items between `||`.
pub fn split_items(line: &str) -> Vec<String> {
    split(line, true)
}

/// The first `N` fields, missing ones empty.
pub(crate) fn fields<const N: usize>(line: &str) -> [String; N] {
    let mut split = split_fields(line).into_iter();
    std::array::from_fn(|_| split.next().unwrap_or_default())
}

/// Whether a line holds any unescaped `|`.
pub(crate) fn has_separator(line: &str) -> bool {
    let mut before = None;
    line.chars().any(|c| {
        let found = c == '|' && before != Some('\\');
        before = Some(c);
        found
    })
}

/// A trailing line without its newline is incomplete until the fence closes.
pub(crate) fn usable_lines(source: &str, closed: bool) -> Vec<&str> {
    let mut lines: Vec<&str> = source.split('\n').collect();
    if !closed && !source.ends_with('\n') {
        lines.pop();
    }
    lines
        .into_iter()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect()
}

/// A first line without a field separator is an optional title.
pub(crate) fn title_and_rows<'a, 'b>(lines: &'b [&'a str]) -> (&'a str, &'b [&'a str]) {
    match lines.split_first() {
        Some((first, rest)) if !has_separator(first) => (first, rest),
        _ => ("", lines),
    }
}
