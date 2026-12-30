//! `@` mentions in a sent message, drawn as the composer showed them
//! (`MessageBubble.tsx`): a file by its name, marked, not its whole path. Only
//! the display changes; copy and the model keep the text as sent.

use std::ops::Range;

/// What stands for the mention at the start of `after` (the text behind an
/// `@`), and how many bytes of it the mention takes.
fn mention(after: &str) -> Option<(&str, usize)> {
    let end = after
        .find(|c: char| c.is_whitespace() || c == '@')
        .unwrap_or(after.len());
    let word = &after[..end];
    if word.starts_with("terminal:") {
        return Some(("terminal", end));
    }
    if let Some(number) = word.strip_prefix("element:") {
        let digits = number.len() - number.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        return (digits > 0).then(|| ("element", "element:".len() + digits));
    }
    // A path has a separator, so handles and email addresses stay as written.
    let cut = word.trim_end_matches(['/', '\\']);
    let name = cut.rsplit(['/', '\\']).next().unwrap_or_default();
    (word.contains(['/', '\\']) && word.len() > 1 && !name.is_empty()).then_some((name, end))
}

/// What a sent message carries besides its words: a skill, a rule, a server or
/// `/image` picked with `/`, or an element picked in the browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    /// `skill`, `rule`, `mcp`, `image` or `element`.
    pub kind: String,
    pub title: String,
    /// An element's `@element:N` token in the words.
    pub marker: Option<String>,
    /// What hovering it says.
    pub hint: Option<String>,
}

/// The room a pill's icon stands in, and the one behind its words: wide spaces,
/// so the words stay one text that wraps and can be selected. The joiners keep
/// a line from ending inside the pill.
pub(crate) const BEFORE: &str = "\u{2003}\u{2002}\u{2060}";
pub(crate) const BEHIND: &str = "\u{2060}\u{2004}";

/// A pill's words as one piece: it goes to the next line whole. One longer than
/// a line still breaks, where it has to.
fn whole(name: &str) -> String {
    let mut out = String::with_capacity(name.len() * 2);
    for c in name.chars() {
        match c {
            ' ' => out.push('\u{a0}'),
            '-' | '/' | '\\' | '.' | '>' | '\u{2026}' => out.extend([c, '\u{2060}']),
            _ => out.push(c),
        }
    }
    out
}

/// What a pill in the words stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Stands {
    /// The path as written.
    Path(String),
    Terminal,
    Element,
    /// The chip at this place in the message's own.
    Chip(usize),
}

/// A pill in the words: the bytes it covers, its icon's room included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    pub range: Range<usize>,
    pub stands: Stands,
}

impl Mark {
    /// The pill's own words.
    pub fn words(&self) -> Range<usize> {
        self.range.start + BEFORE.len()..self.range.end - BEHIND.len()
    }
}

/// The words to show, the pills in them, and the chips that have no place
/// there (saved before pills kept their place): those go in a row of their own.
/// A file mention reads by its name, an element by its pill's words.
pub(crate) fn marked_words<'a>(text: &str, chips: &'a [Chip]) -> (String, Vec<Mark>, Vec<&'a Chip>) {
    let mut placed = vec![false; chips.len()];
    let mut shown = String::with_capacity(text.len());
    let mut marked: Vec<Mark> = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('@') {
        let after = &rest[at + 1..];
        shown.push_str(&rest[..at]);
        match mention(after) {
            Some((name, taken)) => {
                let token = &rest[at..at + 1 + taken];
                let element = chips.iter().position(|c| c.marker.as_deref() == Some(token));
                let (name, stands) = match element {
                    Some(n) => {
                        placed[n] = true;
                        (chips[n].title.as_str(), Stands::Chip(n))
                    }
                    None => (name, match name {
                        "terminal" if after.starts_with("terminal:") => Stands::Terminal,
                        "element" if after.starts_with("element:") => Stands::Element,
                        _ => Stands::Path(after[..taken].to_string()),
                    }),
                };
                let start = shown.len();
                shown.extend([BEFORE, &whole(name), BEHIND]);
                marked.push(Mark { range: start..shown.len(), stands });
                rest = &after[taken..];
            }
            None => {
                shown.push('@');
                rest = after;
            }
        }
    }
    shown.push_str(rest);
    for (n, chip) in chips.iter().enumerate() {
        if chip.marker.is_some() {
            continue;
        }
        let token = format!("/{}", chip.title);
        let found = shown
            .match_indices(&token)
            .map(|(at, _)| at..at + token.len())
            .find(|range| marked.iter().all(|Mark { range: other, .. }| range.end <= other.start || other.end <= range.start));
        if let Some(range) = found {
            let pill = format!("{BEFORE}{}{BEHIND}", whole(&token));
            let wider = pill.len() - token.len();
            shown.replace_range(range.clone(), &pill);
            for later in marked.iter_mut().filter(|mark| mark.range.start >= range.end) {
                later.range = later.range.start + wider..later.range.end + wider;
            }
            marked.push(Mark { range: range.start..range.end + wider, stands: Stands::Chip(n) });
            placed[n] = true;
        }
    }
    marked.sort_by_key(|mark| mark.range.start);
    let loose = chips.iter().zip(placed).filter_map(|(c, placed)| (!placed).then_some(c)).collect();
    (shown, marked, loose)
}

#[cfg(test)]
mod tests {
    use super::{marked_words, Chip, Mark, Stands, BEFORE, BEHIND};

    /// Without the room the icons stand in, and what keeps a pill whole.
    fn plain(shown: &str) -> String {
        shown.replace(BEFORE, "").replace(BEHIND, "").replace('\u{2060}', "").replace('\u{a0}', " ")
    }

    fn names(shown: &str, marks: &[Mark]) -> Vec<String> {
        for mark in marks {
            assert!(shown[mark.range.clone()].starts_with(BEFORE) && shown[mark.range.clone()].ends_with(BEHIND));
        }
        marks.iter().map(|mark| plain(&shown[mark.words()])).collect()
    }

    fn marked(text: &str) -> (String, Vec<String>) {
        let (shown, marks, _) = marked_words(text, &[]);
        (plain(&shown), names(&shown, &marks))
    }

    fn chip(kind: &str, title: &str, marker: Option<&str>) -> Chip {
        Chip {
            kind: kind.into(),
            title: title.into(),
            marker: marker.map(str::to_string),
            hint: None,
        }
    }

    #[test]
    fn a_chip_is_marked_at_its_token_and_listed_when_it_has_none() {
        let chips = [chip("skill", "tdd", None), chip("skill", "review", None)];
        let (shown, marked, loose) = marked_words("run /tdd on @src/a.rs", &chips);
        assert_eq!(names(&shown, &marked), ["/tdd", "a.rs"]);
        assert_eq!(marked[0].stands, Stands::Chip(0));
        assert_eq!(marked[1].stands, Stands::Path("src/a.rs".into()));
        assert_eq!(loose, [&chips[1]]);
    }

    #[test]
    fn a_picked_element_reads_as_its_pill_where_it_stands() {
        let chips = [
            chip("element", "<button> Save", Some("@element:1")),
            chip("element", "<a>", Some("@element:2")),
        ];
        let (shown, marked, loose) = marked_words("make @element:1 bigger", &chips);
        assert_eq!(plain(&shown), "make <button> Save bigger");
        assert_eq!(names(&shown, &marked), ["<button> Save"]);
        assert_eq!(loose, [&chips[1]], "one with no token stands over the words");
    }

    #[test]
    fn a_file_shows_by_its_name_and_nothing_else_changes() {
        assert_eq!(
            marked(r"@.knowledge\POINT-ME.md first"),
            ("POINT-ME.md first".into(), vec!["POINT-ME.md".into()])
        );
        assert_eq!(marked("see @src/ui/ now").1, ["ui"]);
        assert_eq!(marked("run @terminal:term-1 and @element:2.").0, "run terminal and element.");
        for plain in ["mail a@example.com", "ask @alvan", "@", "a @/ b", "বাংলা @ ঠিক"] {
            assert_eq!(marked(plain), (plain.to_string(), Vec::new()));
        }
    }
}
