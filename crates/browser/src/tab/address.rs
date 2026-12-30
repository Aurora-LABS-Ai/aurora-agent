//! What the address bar loads for what was typed, and the recent places it
//! offers. The rules are today's (`lib/browser/browser-tabs.ts`).

/// A scheme as it is, a bare host over http(s), anything else a web search.
pub fn normalize(input: &str) -> String {
    let text = input.trim();
    if text.is_empty() {
        return "about:blank".into();
    }
    let scheme = text.split_once("://").is_some_and(|(s, _)| {
        s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    });
    if scheme || text.starts_with("about:") {
        return text.into();
    }
    let host = text.split('/').next().unwrap_or(text);
    // Local servers speak plain http; https would fail against a dev server.
    let lower = host.to_ascii_lowercase();
    let local = ["localhost", "127.0.0.1", "[::1]"].iter().any(|name| {
        lower.strip_prefix(name).is_some_and(|rest| {
            rest.is_empty() || rest.strip_prefix(':').is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        })
    });
    if local {
        return format!("http://{text}");
    }
    let dotted = !text.contains(char::is_whitespace)
        && host.rsplit_once('.').is_some_and(|(name, end)| !name.is_empty() && end.chars().count() >= 2);
    if dotted {
        return format!("https://{text}");
    }
    let query: String = text
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    format!("https://www.google.com/search?q={query}")
}

const KEPT: usize = 8;
const OFFERED: usize = 6;

/// Recently visited addresses, newest first. The window saves and restores it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History(pub Vec<String>);

impl History {
    pub fn push(&mut self, url: &str) {
        let url = url.trim();
        if url.is_empty() || url == "about:blank" {
            return;
        }
        self.0.retain(|old| old != url);
        self.0.insert(0, url.into());
        self.0.truncate(KEPT);
    }

    /// Those holding what is typed; all of them for an empty bar.
    pub fn matching(&self, typed: &str) -> Vec<String> {
        let typed = typed.trim().to_lowercase();
        self.0.iter().filter(|url| typed.is_empty() || url.to_lowercase().contains(&typed)).take(OFFERED).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_words_become_an_address() {
        for (typed, loads) in [
            ("", "about:blank"),
            ("https://a.example/x", "https://a.example/x"),
            ("about:blank", "about:blank"),
            ("localhost:5173", "http://localhost:5173"),
            ("127.0.0.1/a", "http://127.0.0.1/a"),
            ("example.com/docs", "https://example.com/docs"),
            ("localhost.example.com", "https://localhost.example.com"),
            ("rust traits?", "https://www.google.com/search?q=rust%20traits%3F"),
            ("v1.2", "https://www.google.com/search?q=v1.2"),
        ] {
            assert_eq!(normalize(typed), loads, "{typed}");
        }
    }

    #[test]
    fn history_keeps_eight_newest_first_and_offers_six() {
        let mut history = History::default();
        history.push("about:blank");
        for n in 0..10 {
            history.push(&format!("https://{n}.example"));
        }
        history.push("https://3.example");
        assert_eq!(history.0.len(), 8);
        assert_eq!(history.0[0], "https://3.example");
        assert_eq!(history.matching("").len(), 6);
        assert_eq!(history.matching("9."), ["https://9.example"]);
    }
}
