//! Code colours for a diff's lines (`DiffView.tsx` uses the same GitHub
//! colours). Each side is read whole, so a string or comment that starts above
//! the shown lines is still coloured as one.

use std::ops::Range;
use std::path::Path;
use std::sync::LazyLock;

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxSet};
use syntect::util::LinesWithEndings;

/// What a run of code is, coloured by `theme::syntax_colors`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Keyword,
    Str,
    Comment,
    Number,
    Function,
    Type,
    Constant,
    Operator,
    Tag,
    Attribute,
}

pub type Spans = Vec<(Range<usize>, Token)>;

/// Past this a side is shown plain, as today.
const MOST_BYTES: usize = 50_000;

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

fn token(scope: Scope) -> Option<Token> {
    let scope = scope.build_string();
    let is = |prefix: &str| {
        scope == prefix
            || scope
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('.'))
    };
    // Delimiters belong to what they delimit.
    if is("punctuation.definition.string") || is("punctuation.definition.comment") {
        None
    } else if is("comment") {
        Some(Token::Comment)
    } else if is("string") {
        Some(Token::Str)
    } else if is("constant.numeric") {
        Some(Token::Number)
    } else if is("constant") || is("support.constant") {
        Some(Token::Constant)
    } else if is("keyword.operator") {
        Some(Token::Operator)
    } else if is("keyword") || is("storage") {
        Some(Token::Keyword)
    } else if is("entity.name.function") || is("support.function") {
        Some(Token::Function)
    } else if is("entity.name.tag") {
        Some(Token::Tag)
    } else if is("entity.other.attribute-name") {
        Some(Token::Attribute)
    } else if is("entity.name") || is("support.type") || is("support.class") {
        Some(Token::Type)
    } else {
        None
    }
}

/// Reads a file's lines in order; what stands open at a line's end is known at
/// the next one's start.
#[derive(Clone)]
struct Reader {
    parser: ParseState,
    scopes: ScopeStack,
}

impl Reader {
    /// By the file's extension; `None` for an unknown one.
    fn of(kind: &str) -> Option<Self> {
        let syntax = SYNTAXES
            .find_syntax_by_extension(kind)
            .filter(|s| !kind.is_empty() && s.name != "Plain Text")?;
        Some(Self {
            parser: ParseState::new(syntax),
            scopes: ScopeStack::new(),
        })
    }

    fn line(&mut self, line: &str) -> Spans {
        let mut spans = Spans::new();
        let length = line.trim_end_matches(['\n', '\r']).len();
        if let Ok(operations) = self.parser.parse_line(line, &SYNTAXES) {
            let mut at = 0;
            let mut push = |from: usize, to: usize, scopes: &ScopeStack| {
                let (from, to) = (from.min(length), to.min(length));
                let found = scopes.scopes.iter().rev().find_map(|s| token(*s));
                if let Some(found) = found.filter(|_| to > from) {
                    match spans.last_mut() {
                        Some((last, kind)) if last.end == from && *kind == found => last.end = to,
                        _ => spans.push((from..to, found)),
                    }
                }
            };
            for (index, operation) in operations {
                push(at, index, &self.scopes);
                let _ = self.scopes.apply(&operation);
                at = index;
            }
            push(at, line.len(), &self.scopes);
        }
        spans
    }
}

/// The coloured runs of every line of `text`, offsets within the line. Empty
/// for a file of an unknown kind or one too big.
pub fn lines_colored(path: &str, text: &str) -> Vec<Spans> {
    Growing::default().colored(path, text)
}

/// A line this long is left plain until it is finished: it would be read again
/// from its start with every letter.
const MOST_OPEN_LINE: usize = 2_000;

/// The colours of a text that is still being written. A line that is finished
/// is read once, so a long file costs no more at its end than at its start.
#[derive(Default)]
pub(super) struct Growing {
    /// The file's extension.
    kind: String,
    reader: Option<Reader>,
    /// The finished lines, as read.
    read: String,
    lines: Vec<Spans>,
}

impl Growing {
    /// What [`lines_colored`] says of `text`, which has grown since last time.
    pub fn colored(&mut self, path: &str, text: &str) -> Vec<Spans> {
        if text.len() > MOST_BYTES {
            return Vec::new();
        }
        // Only the kind of file counts: its answer may say the path in full.
        let kind = Path::new(path).extension().and_then(|kind| kind.to_str()).unwrap_or_default();
        if self.kind != kind || !text.starts_with(&self.read) {
            *self = Self {
                kind: kind.to_string(),
                reader: Reader::of(kind),
                ..Self::default()
            };
        }
        let Some(reader) = &mut self.reader else {
            return Vec::new();
        };
        let finished = text.rfind('\n').map_or(0, |at| at + 1);
        for line in LinesWithEndings::from(&text[self.read.len()..finished]) {
            self.lines.push(reader.line(line));
        }
        self.read.push_str(&text[self.read.len()..finished]);
        let mut out = self.lines.clone();
        let open = &text[finished..];
        if !open.is_empty() && open.len() <= MOST_OPEN_LINE {
            out.push(reader.clone().line(open));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_is_coloured_and_an_unknown_kind_is_not() {
        let lines = lines_colored("a.rs", "let s = \"hi\"; // why\n/* open\nstill */ fn f() {}\n");
        let first = "let s = \"hi\"; // why";
        let words: Vec<(&str, Token)> = lines[0].iter().map(|(r, t)| (&first[r.clone()], *t)).collect();
        assert!(words.contains(&("let", Token::Keyword)), "{words:?}");
        assert!(words.contains(&("\"hi\"", Token::Str)), "{words:?}");
        assert!(words.iter().any(|(_, t)| *t == Token::Comment), "{words:?}");
        // A comment opened on the line above still colours this one.
        assert_eq!(lines[2].first().map(|(_, t)| *t), Some(Token::Comment));
        assert!(lines_colored("a.unknownkind", "let x").is_empty());
    }

    /// Letter by letter it says the same as the whole read at once.
    #[test]
    fn a_growing_text_is_coloured_like_a_finished_one() {
        let text = "let s = \"hi\"; // why\n/* é open\nstill */ fn f() {}\n\nlet n = 12;";
        let mut growing = Growing::default();
        for (at, letter) in text.char_indices() {
            let so_far = &text[..at + letter.len_utf8()];
            assert_eq!(growing.colored("a.rs", so_far), lines_colored("a.rs", so_far), "{so_far:?}");
        }
        // Another text, or another kind of file, starts over.
        assert_eq!(growing.colored("a.rs", "fn g"), lines_colored("a.rs", "fn g"));
        assert!(growing.colored("a.unknownkind", "fn g").is_empty());
    }
}
