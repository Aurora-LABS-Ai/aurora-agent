//! Search as today's `lib/search/text-match.ts` and `settings-search.ts`: every
//! typed word must be found, in any order, at the start of a word; a near miss
//! counts only when asked for (the "did you mean").

/// Below this a query is treated as absent.
pub const MIN_QUERY: usize = 2;

/// The comparable form of what was typed, or `""` when it is not yet a query.
pub fn normalize(raw: &str) -> String {
    let value = raw.trim().to_lowercase();
    if value.chars().count() >= MIN_QUERY {
        value
    } else {
        String::new()
    }
}

fn tokens(query: &str) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for token in query.to_lowercase().split_whitespace() {
        if !seen.iter().any(|t| t == token) {
            seen.push(token.to_string());
        }
    }
    seen
}

/// Lowercased characters and where each word starts. A capital after a small
/// letter starts a word too ("QuantumHUB").
struct Text {
    lower: Vec<char>,
    starts: Vec<usize>,
}

fn prepare(text: &str) -> Text {
    let original: Vec<char> = text.chars().collect();
    let lower: Vec<char> = original
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    let starts = (0..lower.len())
        .filter(|&i| {
            lower[i].is_alphanumeric()
                && (i == 0
                    || !lower[i - 1].is_alphanumeric()
                    || (original[i].is_uppercase() && original[i - 1].is_lowercase()))
        })
        .collect();
    Text { lower, starts }
}

/// Insert, delete, replace and swapping neighbours each cost one.
fn edit_distance(a: &[char], b: &[char], max: usize) -> usize {
    if a.len().abs_diff(b.len()) > max {
        return max + 1;
    }
    let mut before: Vec<usize> = Vec::new();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i];
        let mut best = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut value = (previous[j] + 1)
                .min(row[j - 1] + 1)
                .min(previous[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                value = value.min(before[j - 2] + 1);
            }
            row.push(value);
            best = best.min(value);
        }
        if best > max {
            return max + 1;
        }
        before = previous;
        previous = row;
    }
    previous[b.len()]
}

fn typo_budget(token: &str) -> usize {
    match token.chars().count() {
        8.. => 2,
        4.. => 1,
        _ => 0,
    }
}

fn found(text: &Text, token: &[char]) -> bool {
    if text
        .starts
        .iter()
        .any(|&at| text.lower[at..].starts_with(token))
    {
        return true;
    }
    // ".json": a word that opens with punctuation is looked for as written.
    token.first().is_some_and(|c| !c.is_alphanumeric())
        && text.lower.windows(token.len()).any(|w| w == token)
}

fn found_token(text: &Text, token: &str) -> bool {
    let chars: Vec<char> = token.chars().collect();
    if found(text, &chars) {
        return true;
    }
    // "work-card" against "work card": each piece must be there.
    let parts: Vec<&str> = token
        .split(|c: char| !c.is_alphanumeric())
        .filter(|p| !p.is_empty())
        .collect();
    let split = parts.len() > 1 || (parts.len() == 1 && parts[0] != token);
    split
        && parts
            .iter()
            .all(|p| found(text, &p.chars().collect::<Vec<_>>()))
}

/// Does `text` hold every word of the query?
pub fn matches(text: &str, query: &str) -> bool {
    let text = prepare(text);
    tokens(query).iter().all(|t| found_token(&text, t))
}

/// Does a word of `text` begin like `token`, give or take a typo? The first
/// letter must be right.
fn near(text: &Text, token: &[char]) -> bool {
    let budget = typo_budget(&token.iter().collect::<String>());
    if budget == 0 {
        return false;
    }
    text.starts.iter().any(|&at| {
        if text.lower.get(at) != token.first() {
            return false;
        }
        let word: Vec<char> = text.lower[at..]
            .iter()
            .copied()
            .take_while(|c| c.is_alphanumeric())
            .collect();
        (token.len() - 1..=token.len() + 1)
            .filter(|&length| length <= word.len())
            .any(|length| edit_distance(token, &word[..length], budget) <= budget)
    })
}

/// [`matches`], forgiving a typo in a longer word.
pub fn matches_nearly(text: &str, query: &str) -> bool {
    let text = prepare(text);
    tokens(query)
        .iter()
        .all(|t| found_token(&text, t) || near(&text, &t.chars().collect::<Vec<_>>()))
}

/// Is a thing a result, given what it says itself and what the things around it
/// say? Every word must be in one or the other, and at least one in its own.
pub fn covers(own: &str, ancestry: &str, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let (own, ancestry) = (prepare(own), prepare(ancestry));
    let mut in_own = false;
    for token in tokens(query) {
        if found_token(&own, &token) {
            in_own = true;
        } else if !found_token(&ancestry, &token) {
            return false;
        }
    }
    in_own
}

/// The words of a text, for the "did you mean" vocabulary.
pub fn words_of(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 1)
        .map(str::to_lowercase)
}

/// A corrected query from words that exist, or `None` when nothing needs or
/// allows correcting.
pub fn suggest(query: &str, vocabulary: &[String]) -> Option<String> {
    let mut changed = false;
    let mut corrected = Vec::new();
    for token in tokens(query) {
        if vocabulary.iter().any(|w| w.starts_with(&token)) {
            corrected.push(token);
            continue;
        }
        let budget = typo_budget(&token);
        if budget == 0 {
            return None;
        }
        let chars: Vec<char> = token.chars().collect();
        let best = vocabulary
            .iter()
            .filter(|w| w.chars().next() == chars.first().copied())
            .filter_map(|w| {
                let word: Vec<char> = w.chars().collect();
                let distance = edit_distance(&chars, &word, budget);
                (distance <= budget).then_some((distance, word.len(), w))
            })
            .min()?;
        corrected.push(best.2.clone());
        changed = true;
    }
    changed.then(|| corrected.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_in_any_order() {
        assert!(matches("Reduce motion", "reduce motion"));
        assert!(matches("Reduce motion", "motion reduce"));
        assert!(matches("Kenari quota on the API key", "quota kenari"));
        assert!(!matches("Reduce motion", "reduce colour"));
    }

    #[test]
    fn at_the_start_of_a_word_only() {
        assert!(matches("Context compaction", "compact"));
        assert!(!matches("Skill catalog", "log"));
        assert!(matches("QuantumHUB", "hub"));
        assert!(matches("AgentWindow", "window"));
    }

    #[test]
    fn punctuation_either_way() {
        assert!(matches("Fix the work card jump", "work-card"));
        assert!(matches("Aurora-Agent-IDE", "agent ide"));
        assert!(matches("Project .mcp.json", ".json"));
    }

    #[test]
    fn a_row_needs_one_word_of_its_own() {
        assert!(covers("Sound", "Notifications", "notification sound"));
        assert!(!covers("Volume", "Notifications", "notification"));
        assert!(covers("anything", "", ""));
    }

    #[test]
    fn did_you_mean() {
        let words: Vec<String> = words_of("Notifications Reduce motion Font").collect();
        assert_eq!(
            suggest("notifcation", &words).as_deref(),
            Some("notifications")
        );
        assert_eq!(suggest("moiton", &words).as_deref(), Some("motion"));
        assert_eq!(suggest("fnt", &words), None);
        assert_eq!(suggest("motion", &words), None);
    }

    #[test]
    fn one_letter_is_not_a_query() {
        assert_eq!(normalize(" a "), "");
        assert_eq!(normalize(" Font "), "font");
    }
}
