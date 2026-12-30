//! Which brackets belong together, by colour. A plain scan that knows strings
//! and comments of the usual languages.

/// How the language hides brackets from the count.
struct Syntax {
    /// `//` and `/* */`.
    slashes: bool,
    hash: bool,
    /// `'` opens a character (Rust, C) rather than a string.
    char_quote: bool,
    /// `"` strings may run over several lines.
    long_strings: bool,
}

/// `None` for text that is not code.
fn syntax(language: &str) -> Option<Syntax> {
    let of = |slashes, hash, char_quote, long_strings| {
        Some(Syntax {
            slashes,
            hash,
            char_quote,
            long_strings,
        })
    };
    match language {
        "rs" => of(true, false, true, true),
        "c" | "cpp" | "cs" | "go" | "java" | "kt" | "swift" | "dart" => of(true, false, true, false),
        "ts" | "tsx" | "js" | "jsx" | "php" | "scss" | "less" | "css" | "json" => {
            of(true, false, false, false)
        }
        "py" | "sh" | "ps1" | "rb" | "yaml" | "toml" | "Makefile" | "dockerfile" | "cmake" => {
            of(false, true, false, false)
        }
        _ => None,
    }
}

/// The offset of every bracket that has a partner, with how deep it sits.
pub fn pairs(text: &str, language: &str) -> Vec<(usize, usize)> {
    let Some(syntax) = syntax(language) else {
        return Vec::new();
    };
    let bytes = text.as_bytes();
    let at = |i: usize| bytes.get(i).copied().unwrap_or(0);
    let mut open: Vec<(usize, u8)> = Vec::new();
    let mut found = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        match byte {
            b'/' if syntax.slashes && at(i + 1) == b'/' => i = line_end(bytes, i),
            b'/' if syntax.slashes && at(i + 1) == b'*' => {
                i = text[i + 2..].find("*/").map_or(bytes.len(), |n| i + n + 3);
            }
            b'#' if syntax.hash => i = line_end(bytes, i),
            b'\'' if syntax.char_quote => {
                // `'x'` or `'\n'`; a Rust lifetime has no closing quote.
                let width = text[i + 1..].chars().next().map_or(1, char::len_utf8);
                if at(i + 1) == b'\\' {
                    i = string_end(bytes, i, false);
                } else if at(i + 1 + width) == b'\'' {
                    i += 1 + width;
                }
            }
            b'"' => i = string_end(bytes, i, syntax.long_strings),
            b'\'' => i = string_end(bytes, i, false),
            b'`' => i = string_end(bytes, i, true),
            b'(' => open.push((i, b')')),
            b'[' => open.push((i, b']')),
            b'{' => open.push((i, b'}')),
            b')' | b']' | b'}' => {
                if open.last().is_some_and(|&(_, want)| want == byte) {
                    let (start, _) = open.pop().expect("just seen");
                    found.push((start, open.len()));
                    found.push((i, open.len()));
                }
            }
            _ => {}
        }
        i += 1;
    }
    found.sort_unstable();
    found
}

fn line_end(bytes: &[u8], from: usize) -> usize {
    bytes[from..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(bytes.len(), |n| from + n)
}

/// Where the string opened at `from` closes.
fn string_end(bytes: &[u8], from: usize, long: bool) -> usize {
    let quote = bytes[from];
    let mut i = from + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b if b == quote => return i,
            b'\n' if !long => return i,
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

#[cfg(test)]
mod tests {
    use super::pairs;

    #[test]
    fn depth_counts_only_real_brackets() {
        assert_eq!(pairs("a(b[c])", "rs"), [(1, 0), (3, 1), (5, 1), (6, 0)]);
        assert_eq!(pairs("(\"(\" /* ( */ '(' // (\n)", "rs"), [(0, 0), (22, 0)]);
        assert_eq!(pairs("fn f<'a>(x: &'a str) {}", "rs").len(), 4, "a lifetime");
        assert_eq!(pairs("x = ')'  # (\n[]", "py"), [(13, 0), (14, 0)]);
        assert_eq!(pairs("a ) (] b", "rs"), [], "no partners");
        assert_eq!(pairs("(a)", "md"), []);
    }
}
