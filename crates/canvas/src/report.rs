//! A research report's Markdown: its headings, its footnotes as numbered
//! sources, and the body cut at the headings so the contents list can jump
//! (today's `report-document.ts`).

#[derive(Debug, PartialEq)]
pub struct Heading {
    pub level: usize,
    pub text: String,
    /// Which part of [`Report::parts`] it starts.
    pub part: usize,
}

#[derive(Debug, PartialEq)]
pub struct Source {
    pub n: usize,
    pub label: String,
    pub href: Option<String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub headings: Vec<Heading>,
    pub sources: Vec<Source>,
    /// The body in order; a new part begins at every `##` and `###`.
    pub parts: Vec<String>,
}

/// `[^key]: text` on its own line.
fn definition(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("[^")?;
    let (key, text) = rest.split_once("]:")?;
    (!key.is_empty() && !key.contains(char::is_whitespace)).then_some((key, text.trim()))
}

fn web_address(text: &str) -> Option<(usize, &str)> {
    let at = text.find("https://").or_else(|| text.find("http://"))?;
    let end = text[at..]
        .find(|c: char| c.is_whitespace() || "<>)]".contains(c))
        .map_or(text.len(), |end| at + end);
    Some((at, text[at..end].trim_end_matches(['.', ',', ';', ':'])))
}

fn read_definition(text: &str) -> (String, Option<String>) {
    let Some((at, href)) = web_address(text) else {
        return (text.to_string(), None);
    };
    let before = &text[..at];
    let label = match before.strip_suffix("](").and_then(|b| b.rsplit_once('[')) {
        // `[name](address)`
        Some((_, name)) => name.trim().to_string(),
        None => before
            .trim_end_matches(|c: char| c.is_whitespace() || "—–-<(".contains(c))
            .to_string(),
    };
    let label = if label.is_empty() {
        href.to_string()
    } else {
        label
    };
    (label, Some(href.to_string()))
}

pub fn parse(source: &str) -> Report {
    let mut defined: Vec<(String, String, Option<String>)> = Vec::new();
    let mut lines = Vec::new();
    let mut fence: Option<char> = None;
    for line in source.lines() {
        let trimmed = line.trim_start();
        let mark = trimmed.chars().next().filter(|c| *c == '`' || *c == '~');
        let fences = mark.is_some_and(|m| trimmed.chars().take_while(|c| *c == m).count() >= 3);
        let code = fence.is_some() || fences;
        if fences {
            match fence {
                None => fence = mark,
                Some(open) if Some(open) == mark => fence = None,
                Some(_) => {}
            }
        }
        match definition(line).filter(|_| !code) {
            Some((key, text)) => {
                if !defined.iter().any(|(k, ..)| k == key) {
                    let (label, href) = read_definition(text);
                    defined.push((key.to_string(), label, href));
                }
            }
            None => lines.push((line, code)),
        }
    }

    // Numbered in the order the body cites them, then the uncited ones.
    let mut order: Vec<usize> = Vec::new();
    for (line, _) in lines.iter().filter(|(_, code)| !code) {
        let mut rest = *line;
        while let Some(at) = rest.find("[^") {
            rest = &rest[at + 2..];
            let Some(end) = rest.find(']') else { break };
            if let Some(found) = defined.iter().position(|(k, ..)| *k == rest[..end]) {
                if !order.contains(&found) {
                    order.push(found);
                }
            }
        }
    }
    order.extend((0..defined.len()).filter(|at| !order.contains(at)).collect::<Vec<_>>());

    let mut report = Report::default();
    let mut part = String::new();
    for (line, code) in lines {
        let mut line = line.to_string();
        if !code {
            for (n, &at) in order.iter().enumerate() {
                let (key, _, href) = &defined[at];
                let shown = match href {
                    Some(href) => format!("[\\[{}\\]]({href})", n + 1),
                    None => format!("\\[{}\\]", n + 1),
                };
                line = line.replace(&format!("[^{key}]"), &shown);
            }
            let level = line.chars().take_while(|c| *c == '#').count();
            if (2..=3).contains(&level) && line[level..].starts_with(' ') {
                if !part.trim().is_empty() {
                    report.parts.push(std::mem::take(&mut part));
                }
                report.headings.push(Heading {
                    level,
                    text: line[level..].trim().to_string(),
                    part: report.parts.len(),
                });
            }
        }
        part.push_str(&line);
        part.push('\n');
    }
    if !part.trim().is_empty() {
        report.parts.push(part);
    }
    report.sources = order
        .iter()
        .enumerate()
        .map(|(n, &at)| Source {
            n: n + 1,
            label: defined[at].1.clone(),
            href: defined[at].2.clone(),
        })
        .collect();
    report
}
