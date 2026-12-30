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

/// The coloured runs of every line of `text`, offsets within the line. Empty
/// for a file of an unknown kind or one too big.
pub fn lines_colored(path: &str, text: &str) -> Vec<Spans> {
    let extension = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    if extension.is_empty() || text.len() > MOST_BYTES {
        return Vec::new();
    }
    let syntaxes = &*SYNTAXES;
    let Some(syntax) = syntaxes
        .find_syntax_by_extension(extension)
        .filter(|s| s.name != "Plain Text")
    else {
        return Vec::new();
    };
    let mut parser = ParseState::new(syntax);
    let mut scopes = ScopeStack::new();
    let mut out = Vec::new();
    for line in LinesWithEndings::from(text) {
        let mut spans = Spans::new();
        let length = line.trim_end_matches(['\n', '\r']).len();
        if let Ok(operations) = parser.parse_line(line, syntaxes) {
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
                push(at, index, &scopes);
                let _ = scopes.apply(&operation);
                at = index;
            }
            push(at, line.len(), &scopes);
        }
        out.push(spans);
    }
    out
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
}
