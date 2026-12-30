//! A Markdown document cut into its plain stretches and its layout fences, for
//! a place that draws Markdown with something else.

#[derive(Debug, PartialEq)]
pub enum Segment {
    Markdown(String),
    Layout {
        language: String,
        source: String,
        /// False while the closing fence has not arrived.
        closed: bool,
    },
}

/// A fence's mark, length and info word.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let rest = line.trim_start();
    if line.len() - rest.len() > 3 {
        return None;
    }
    let mark = rest.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let length = rest.chars().take_while(|c| *c == mark).count();
    (length >= 3).then(|| {
        let info = rest[length..].split_whitespace().next().unwrap_or_default();
        (mark, length, info)
    })
}

pub fn split(markdown: &str) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut plain = String::new();
    let mut lines = markdown.lines();
    while let Some(line) = lines.next() {
        let Some((mark, length, info)) = fence(line) else {
            plain.push_str(line);
            plain.push('\n');
            continue;
        };
        let closes = |l: &str| {
            fence(l).is_some_and(|(m, n, info)| m == mark && n >= length && info.is_empty())
        };
        let mut inside = String::new();
        let mut closed = false;
        for line in lines.by_ref() {
            if closes(line) {
                closed = true;
                break;
            }
            inside.push_str(line);
            inside.push('\n');
        }
        if crate::handles(info) {
            if !plain.trim().is_empty() {
                segments.push(Segment::Markdown(std::mem::take(&mut plain)));
            }
            plain.clear();
            segments.push(Segment::Layout {
                language: info.to_string(),
                source: inside.trim_end().to_string(),
                closed,
            });
        } else {
            // Any other fence stays as written, fences and all.
            plain.push_str(line);
            plain.push('\n');
            plain.push_str(&inside);
            if closed {
                let marks: String = std::iter::repeat_n(mark, length).collect();
                plain.push_str(&marks);
                plain.push('\n');
            }
        }
    }
    if !plain.trim().is_empty() {
        segments.push(Segment::Markdown(plain));
    }
    segments
}
