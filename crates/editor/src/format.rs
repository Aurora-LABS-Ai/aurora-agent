//! What a file looks like on disk, so a save gives it back the same way:
//! its encoding, its byte-order mark, its line endings and its indentation.
//! Pure functions, no window.

/// How the bytes spell the characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// Anything that is not the above and is not binary: every byte is one
    /// character, so it always opens and saves back byte for byte.
    Windows1252,
}

impl Encoding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 with BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Windows1252 => "Windows-1252",
        }
    }
}

/// The line endings the file had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    Crlf,
    /// Both, or a lone CR. The text keeps them exactly; nothing is converted.
    Mixed,
}

impl LineEnding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::Crlf => "CRLF",
            Self::Mixed => "Mixed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub encoding: Encoding,
    pub line_ending: LineEnding,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Decoded {
    /// What the editor shows and edits. CRLF files are held with LF.
    pub text: String,
    pub format: Format,
}

/// The characters of Windows-1252 in 0x80..0xA0; the five unused slots map to
/// the control characters of the same number, so nothing is lost.
const HIGH: [char; 32] = [
    '\u{20ac}', '\u{81}', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2c6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8d}', '\u{17d}', '\u{8f}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2dc}', '\u{2122}', '\u{161}', '\u{203a}', '\u{153}', '\u{9d}', '\u{17e}', '\u{178}',
];

/// How far into a file a zero byte still means "not text".
const SNIFF: usize = 8 * 1024;

/// The text of a file, or `None` for a binary one.
pub fn decode(bytes: &[u8]) -> Option<Decoded> {
    let (encoding, text) = if let Some(rest) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        (Encoding::Utf8Bom, std::str::from_utf8(rest).ok()?.to_string())
    } else if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        (Encoding::Utf16Le, utf16(rest, u16::from_le_bytes)?)
    } else if let Some(rest) = bytes.strip_prefix(&[0xfe, 0xff]) {
        (Encoding::Utf16Be, utf16(rest, u16::from_be_bytes)?)
    } else {
        if bytes[..bytes.len().min(SNIFF)].contains(&0) {
            return None;
        }
        match std::str::from_utf8(bytes) {
            Ok(text) => (Encoding::Utf8, text.to_string()),
            Err(_) => (Encoding::Windows1252, windows_1252(bytes)),
        }
    };
    if text.contains('\0') {
        return None;
    }
    let line_ending = line_ending(&text);
    let text = match line_ending {
        LineEnding::Crlf => text.replace("\r\n", "\n"),
        LineEnding::Lf | LineEnding::Mixed => text,
    };
    Some(Decoded {
        text,
        format: Format {
            encoding,
            line_ending,
        },
    })
}

/// The bytes to write for `text`. Fails only when the file's encoding cannot
/// hold a character that was typed.
pub fn encode(text: &str, format: Format) -> Result<Vec<u8>, String> {
    let text = match format.line_ending {
        LineEnding::Crlf => std::borrow::Cow::Owned(to_crlf(text)),
        LineEnding::Lf | LineEnding::Mixed => std::borrow::Cow::Borrowed(text),
    };
    Ok(match format.encoding {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf8Bom => {
            let mut out = vec![0xef, 0xbb, 0xbf];
            out.extend_from_slice(text.as_bytes());
            out
        }
        Encoding::Utf16Le => utf16_bytes(&text, [0xff, 0xfe], u16::to_le_bytes),
        Encoding::Utf16Be => utf16_bytes(&text, [0xfe, 0xff], u16::to_be_bytes),
        Encoding::Windows1252 => text
            .chars()
            .map(|c| {
                windows_1252_byte(c).ok_or_else(|| {
                    format!(
                        "This file is saved as Windows-1252, which cannot hold the character \
                         \u{201c}{c}\u{201d} (U+{:04X}).",
                        c as u32
                    )
                })
            })
            .collect::<Result<_, _>>()?,
    })
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    char::decode_utf16(pairs.iter().map(|pair| unit(*pair)))
        .collect::<Result<String, _>>()
        .ok()
}

fn utf16_bytes(text: &str, mark: [u8; 2], unit: fn(u16) -> [u8; 2]) -> Vec<u8> {
    let mut out = mark.to_vec();
    out.extend(text.encode_utf16().flat_map(unit));
    out
}

fn windows_1252(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9f => HIGH[usize::from(b - 0x80)],
            _ => char::from(b),
        })
        .collect()
}

fn windows_1252_byte(c: char) -> Option<u8> {
    match c as u32 {
        code @ (0..=0x7f | 0xa0..=0xff) => Some(code as u8),
        _ => HIGH.iter().position(|&h| h == c).map(|i| 0x80 + i as u8),
    }
}

fn line_ending(text: &str) -> LineEnding {
    let bytes = text.as_bytes();
    let (mut lf, mut crlf, mut cr) = (false, false, false);
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'\n' if i > 0 && bytes[i - 1] == b'\r' => crlf = true,
            b'\n' => lf = true,
            b'\r' if bytes.get(i + 1) != Some(&b'\n') => cr = true,
            _ => {}
        }
    }
    match (lf, crlf, cr) {
        (false, true, false) => LineEnding::Crlf,
        (_, false, false) => LineEnding::Lf,
        _ => LineEnding::Mixed,
    }
}

/// LF to CRLF. A CR that is already there (pasted text) is not doubled.
fn to_crlf(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 32);
    let mut previous = '\0';
    for c in text.chars() {
        if c == '\n' && previous != '\r' {
            out.push('\r');
        }
        out.push(c);
        previous = c;
    }
    out
}

/// How a file indents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Indent {
    pub width: usize,
    pub tabs: bool,
}

impl Default for Indent {
    fn default() -> Self {
        Self {
            width: 4,
            tabs: false,
        }
    }
}

impl Indent {
    pub fn label(self) -> String {
        if self.tabs {
            "Tabs".into()
        } else {
            format!("Spaces: {}", self.width)
        }
    }
}

/// Read from the first few thousand lines: tabs if more lines start with a tab
/// than with spaces, else the most common step between indented lines.
pub fn detect_indent(text: &str) -> Indent {
    let (mut tab_lines, mut space_lines) = (0usize, 0usize);
    let mut steps = [0usize; 9];
    let mut previous = 0usize;
    for line in text.lines().take(5000) {
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with('\t') {
            tab_lines += 1;
            continue;
        }
        let spaces = line.len() - line.trim_start_matches(' ').len();
        // A comment's " * " lines say nothing about the indent.
        if line[spaces..].starts_with('*') {
            continue;
        }
        if spaces > 0 {
            space_lines += 1;
        }
        let step = spaces.abs_diff(previous);
        if (2..=8).contains(&step) {
            steps[step] += 1;
        }
        previous = spaces;
    }
    if tab_lines > space_lines {
        return Indent {
            width: 4,
            tabs: true,
        };
    }
    let width = (2..=8)
        .filter(|&w| steps[w] > 0)
        .max_by_key(|&w| (steps[w], std::cmp::Reverse(w)))
        .unwrap_or(Indent::default().width);
    Indent { width, tabs: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(bytes: &[u8]) -> Format {
        let decoded = decode(bytes).expect("text");
        assert_eq!(encode(&decoded.text, decoded.format).unwrap(), bytes);
        decoded.format
    }

    #[test]
    fn every_kind_of_file_comes_back_byte_for_byte() {
        use Encoding::*;
        use LineEnding::*;
        let cases: &[(&[u8], Encoding, LineEnding)] = &[
            (b"", Utf8, Lf),
            (b"a\nb\n", Utf8, Lf),
            (b"a\nb", Utf8, Lf),
            (b"a\r\nb\r\n", Utf8, Crlf),
            (b"a\r\nb", Utf8, Crlf),
            (b"a\r\nb\nc\r\n", Utf8, Mixed),
            (b"a\rb\r", Utf8, Mixed),
            (b"a\r\r\n", Utf8, Mixed),
            (b"\xef\xbb\xbfhi\r\n", Utf8Bom, Crlf),
            (b"\xff\xfeh\0i\0\r\0\n\0", Utf16Le, Crlf),
            (b"\xfe\xff\0h\0i\0\n", Utf16Be, Lf),
            (b"caf\xe9 \x80 \x81 \x9f\r\n", Windows1252, Crlf),
            ("\u{4f60}\u{597d}\n".as_bytes(), Utf8, Lf),
        ];
        for (bytes, encoding, ending) in cases {
            let format = round_trip(bytes);
            assert_eq!((format.encoding, format.line_ending), (*encoding, *ending), "{bytes:?}");
        }
        let all: Vec<u8> = (1..=255).collect();
        round_trip(&all);
    }

    #[test]
    fn a_zero_byte_means_binary() {
        assert_eq!(decode(b"MZ\x90\0\x03\0"), None);
        assert_eq!(decode(b"\xff\xfeh"), None, "half a UTF-16 unit");
    }

    #[test]
    fn a_new_line_typed_into_a_crlf_file_is_crlf() {
        let format = decode(b"a\r\nb\r\n").unwrap().format;
        assert_eq!(encode("a\nnew\nb\n", format).unwrap(), b"a\r\nnew\r\nb\r\n");
        assert_eq!(encode("pasted\r\nline", format).unwrap(), b"pasted\r\nline");
    }

    #[test]
    fn a_character_the_encoding_cannot_hold_is_refused() {
        let format = decode(b"caf\xe9").unwrap().format;
        let error = encode("caf\u{e9} \u{4f60}", format).unwrap_err();
        assert!(error.contains("Windows-1252") && error.contains("U+4F60"), "{error}");
    }

    #[test]
    fn indentation_is_read_from_the_file() {
        let two = "a {\n  b {\n    c\n  }\n}\n";
        assert_eq!(detect_indent(two), Indent { width: 2, tabs: false });
        let four = "def a():\n    if x:\n        pass\n";
        assert_eq!(detect_indent(four), Indent { width: 4, tabs: false });
        assert!(detect_indent("a\n\tb\n\t\tc\n").tabs);
        assert_eq!(detect_indent("plain\ntext\n"), Indent::default());
    }
}
