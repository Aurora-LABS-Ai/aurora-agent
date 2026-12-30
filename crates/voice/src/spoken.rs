//! What of a reply is said out loud, found while it is still being written
//! (`lib/speech/spoken-text.ts`).
//!
//! Every word of its text is: paragraphs, list items, headings. Nothing of its
//! formatting is: markdown marks, code blocks, layouts (fenced too), tables,
//! pictures. Sentences come out as soon as they are complete. Text arrives in
//! pieces of any size, so a line is only read once it is known what kind of
//! line it is.

use std::sync::LazyLock;

use regex::Regex;

/// Longer than this (in characters) without a sentence end and it is cut at a
/// comma or a space.
const LONGEST: usize = 260;

#[derive(Debug, PartialEq)]
pub struct Piece {
    pub text: String,
    /// The first sentence of a paragraph, list item or heading: a longer pause
    /// comes before it.
    pub starts_part: bool,
}

fn regex(pattern: &str) -> Regex {
    // Every pattern is a constant checked by the tests below.
    Regex::new(pattern).unwrap_or_else(|error| panic!("{pattern}: {error}"))
}

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| regex($pattern));
    };
}

re!(FENCE, r"^\s*(`{3,}|~{3,})");
re!(TABLE, r"^\s*\|");
re!(RULE, r"^\s*(?:[-*_=]\s*){3,}$");
re!(HEADING, r"^\s*#{1,6}(?:\s|$)");
re!(HEADING_START, r"^\s*#{1,6}\s*");
re!(HEADING_END, r"\s+#+\s*$");
// List bullets and numbers with their checkbox, and quote bars.
re!(MARKER, r"^\s*(?:(?:[-*+]|\d{1,3}[.)])\s+(?:\[[ xX]\]\s+)?|>\s?)+");
// A line that is only the start of a marker so far.
re!(UNDECIDED, r"^\s*(?:[`~]{0,2}|[-*+_=\s]+|\d{1,3}[.)]?\s*|[>\s]+|(?:[-*+]|\d{1,3}[.)])\s+\[[ xX]?\]?\s*)$");
re!(SENTENCE_END, r#"[.!?…]+["'”’)\]*_]*\s+"#);
// `Dr.`, `e.g.` and initials end with a full stop that ends nothing.
re!(NOT_AN_END, r"(?:\b(?i:mr|mrs|ms|dr|prof|sr|jr|st|vs|etc|no|e\.g|i\.e|a\.m|p\.m)|\b[A-Za-z])\.\s*$");
re!(IMAGE, r"!\[[^\]]*\]\([^)]*\)");
re!(LINK, r"\[([^\]]*)\]\([^)]*\)");
re!(ADDRESS, r"\bhttps?://\S+");
re!(TAG, r"</?[a-zA-Z][^>]*>");
// A commit's number, with the word that leads into it.
re!(COMMIT, r"\s*(?:\b(?:as|in|commit)\s+)?`?\b([0-9a-f]{7,40})\b`?");
re!(MARKS, r"\*{1,3}|~~|`");
re!(UNDERSCORES, r"_{1,3}");
re!(PICTOGRAPH, r"[\p{Extended_Pictographic}\x{FE0F}\x{200D}]");
re!(SPACES, r"\s+");
re!(SPACE_BEFORE, r"\s+([.,;:!?])");

fn word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Underscores used as marks; those inside a name (`file_read`) stay.
fn drop_underscores(text: &str) -> String {
    UNDERSCORES
        .replace_all(text, |found: &regex::Captures<'_>| {
            let at = found.get(0).map_or(0..0, |m| m.range());
            let inside = word(text[..at.start].chars().next_back()) && word(text[at.end..].chars().next());
            if inside { found[0].to_string() } else { String::new() }
        })
        .into_owned()
}

/// Markdown as plain words. Empty when nothing in it can be said.
pub fn plain_words(markdown: &str) -> String {
    let text = IMAGE.replace_all(markdown, "");
    let text = LINK.replace_all(&text, "$1");
    let text = ADDRESS.replace_all(&text, "link");
    let text = TAG.replace_all(&text, "");
    let text = COMMIT.replace_all(&text, |found: &regex::Captures<'_>| {
        let number = &found[1];
        let mixed = number.bytes().any(|b| b.is_ascii_digit()) && number.bytes().any(|b| b.is_ascii_alphabetic());
        if mixed { String::new() } else { found[0].to_string() }
    });
    let text = MARKS.replace_all(&text, "");
    let text = drop_underscores(&text);
    let text = PICTOGRAPH.replace_all(&text, "");
    let text = SPACES.replace_all(&text, " ");
    let text = SPACE_BEFORE.replace_all(&text, "$1");
    let text = text.trim();
    if text.chars().any(char::is_alphanumeric) {
        text.to_string()
    } else {
        String::new()
    }
}

/// A heading or chapter title as a sentence. Capitals would be spelled out.
pub fn spoken_title(title: &str) -> String {
    let words = plain_words(title);
    if words.is_empty() {
        return words;
    }
    let shouted = words.contains(' ') && words == words.to_uppercase();
    let said = if shouted {
        let mut chars = words.chars();
        let first = chars.next().map(String::from).unwrap_or_default();
        first + &chars.as_str().to_lowercase()
    } else {
        words
    };
    if said.ends_with(['.', '!', '?', '…', ':']) {
        said
    } else {
        format!("{said}.")
    }
}

/// Inside a code span or a link, where a full stop ends nothing.
fn is_open(text: &str) -> bool {
    if text.matches('`').count() % 2 == 1 {
        return true;
    }
    let Some(link) = text.rfind('[') else { return false };
    let after = &text[link + 1..];
    let Some(close) = after.find(']') else { return true };
    let rest = &after[close + 1..];
    rest.starts_with('(') && !rest.contains(')')
}

/// Where the first sentence of `text` ends.
fn sentence_end(text: &str) -> Option<usize> {
    for found in SENTENCE_END.find_iter(text) {
        let head = &text[..found.end()];
        if !NOT_AN_END.is_match(head) && !is_open(head) {
            return Some(found.end());
        }
    }
    let longest = text.char_indices().nth(LONGEST)?.0;
    let head = &text[..longest];
    let comma = [", ", "; ", ": "].iter().filter_map(|mark| head.rfind(mark)).max();
    let cut = match comma {
        Some(comma) if comma > longest / 3 => comma + 2,
        _ => head.rfind(' ').map_or(0, |space| space + 1),
    };
    (cut > 0 && !is_open(&text[..cut])).then_some(cut)
}

#[derive(Default)]
pub struct SpokenText {
    /// The unfinished line as it arrived.
    line: String,
    /// It is known to be prose, and `part` already holds it.
    is_prose: bool,
    /// Prose of the open paragraph or list item that has not come out yet.
    part: String,
    /// The mark that closes the code block we are in.
    fence: Option<String>,
    /// The next sentence opens a part.
    continuing: bool,
}

impl SpokenText {
    /// More of the reply. Returns the sentences it completed.
    pub fn push(&mut self, delta: &str) -> Vec<Piece> {
        let mut out = Vec::new();
        let mut lines = delta.split('\n').peekable();
        while let Some(text) = lines.next() {
            self.add_to_line(text, &mut out);
            if lines.peek().is_some() {
                self.end_line(&mut out);
            }
        }
        self.take_sentences(&mut out);
        out
    }

    /// Nothing follows for now (a tool runs, or the reply is over).
    pub fn flush(&mut self) -> Vec<Piece> {
        let mut out = Vec::new();
        if !self.line.is_empty() && self.fence.is_none() {
            self.end_line(&mut out);
        }
        self.end_part(&mut out);
        self.line.clear();
        self.is_prose = false;
        self.fence = None;
        out
    }

    fn add_to_line(&mut self, text: &str, out: &mut Vec<Piece>) {
        if text.is_empty() {
            return;
        }
        self.line.push_str(text);
        if self.fence.is_some() {
            return;
        }
        if self.is_prose {
            self.part.push_str(text);
            return;
        }
        let line = &self.line;
        if UNDECIDED.is_match(line) || FENCE.is_match(line) || TABLE.is_match(line) || HEADING_START.is_match(line) {
            return;
        }
        let line = line.clone();
        self.start_prose(&line, out);
    }

    fn start_prose(&mut self, line: &str, out: &mut Vec<Piece>) {
        let marker = MARKER.find(line).map_or("", |m| m.as_str());
        // A quote bar carries on the same paragraph; a bullet starts a new one.
        if marker.contains(|c: char| matches!(c, '-' | '*' | '+') || c.is_ascii_digit()) {
            self.end_part(out);
        }
        self.is_prose = true;
        self.part.push_str(&line[marker.len()..]);
    }

    fn end_line(&mut self, out: &mut Vec<Piece>) {
        let line = std::mem::take(&mut self.line);
        let was_prose = std::mem::take(&mut self.is_prose);
        let mark = FENCE.captures(&line).map(|c| c[1].to_string());
        if let Some(open) = &self.fence {
            if mark.as_ref().is_some_and(|m| m.starts_with(open.as_str()) && line.trim() == m) {
                self.fence = None;
            }
            return;
        }
        if was_prose {
            self.part.push(' ');
            return;
        }
        if let Some(mark) = mark {
            self.end_part(out);
            self.fence = Some(mark);
        } else if HEADING.is_match(&line) {
            self.end_part(out);
            let title = HEADING_START.replace(&line, "");
            let title = spoken_title(&HEADING_END.replace(&title, ""));
            if !title.is_empty() {
                self.say(title, out);
            }
            self.continuing = false;
        } else if line.trim().is_empty() || RULE.is_match(&line) || TABLE.is_match(&line) {
            self.end_part(out);
        } else {
            // A whole line that stayed undecided, such as "42.".
            self.start_prose(&line, out);
            self.is_prose = false;
            self.part.push(' ');
        }
    }

    fn take_sentences(&mut self, out: &mut Vec<Piece>) {
        while let Some(end) = sentence_end(&self.part) {
            let text = plain_words(&self.part[..end]);
            self.part.drain(..end);
            if !text.is_empty() {
                self.say(text, out);
            }
        }
    }

    fn end_part(&mut self, out: &mut Vec<Piece>) {
        self.take_sentences(out);
        let text = plain_words(&std::mem::take(&mut self.part));
        if !text.is_empty() {
            let bare = text.trim_end_matches(['"', '\'', '”', '’', ')']);
            let text = if bare.ends_with(['.', '!', '?', '…', ':', ';', ',']) {
                text
            } else {
                format!("{text}.")
            };
            self.say(text, out);
        }
        self.continuing = false;
    }

    fn say(&mut self, text: String, out: &mut Vec<Piece>) {
        out.push(Piece { text, starts_part: !self.continuing });
        self.continuing = true;
    }
}

#[cfg(test)]
mod tests;
