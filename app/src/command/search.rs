//! Which commands a typed line finds, and in what order: the rule of
//! `lib/search/text-match.ts` cut to what the command center needs. Every word
//! typed must be somewhere in the command's title, subtitle or extra words;
//! a title that starts with the line comes before one that only holds it.

use super::Entry;

/// How many are listed before anything is typed.
pub const IDLE_LIMIT: usize = 18;

/// Indexes into `entries` of what to show, grouped: blocks are in the order of
/// their best entry, so no block heading appears twice.
pub fn find(entries: &[Entry], typed: &str) -> Vec<usize> {
    let line = typed.trim().to_lowercase();
    let words: Vec<&str> = line.split_whitespace().collect();
    if words.is_empty() {
        return (0..entries.len()).take(IDLE_LIMIT).collect();
    }
    let mut found: Vec<(u8, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(at, entry)| {
            // A search for settings answers whatever was typed, last.
            if entry.always {
                return Some((u8::MAX, at));
            }
            score(entry, &line, &words).map(|score| (score, at))
        })
        .collect();
    found.sort_by_key(|(score, at)| (*score, *at));
    let mut blocks: Vec<&str> = Vec::new();
    for (_, at) in &found {
        if !blocks.contains(&entries[*at].block) {
            blocks.push(entries[*at].block);
        }
    }
    blocks
        .iter()
        .flat_map(|block| {
            found
                .iter()
                .filter(|(_, at)| entries[*at].block == *block)
                .map(|(_, at)| *at)
        })
        .collect()
}

/// Lower is better; `None` when a word is nowhere.
fn score(entry: &Entry, line: &str, words: &[&str]) -> Option<u8> {
    let title = entry.title.to_lowercase();
    let all = format!(
        "{title} {} {}",
        entry.subtitle.to_lowercase(),
        entry.keywords.to_lowercase()
    );
    if !words.iter().all(|word| all.contains(word)) {
        return None;
    }
    Some(if title.starts_with(line) {
        0
    } else if title.contains(line) {
        1
    } else if words.iter().all(|word| title.contains(word)) {
        2
    } else {
        3
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Run;

    fn entry(block: &'static str, title: &str, keywords: &str) -> Entry {
        Entry::new(block, title, Run::Home).keywords(keywords)
    }

    fn titles(entries: &[Entry], typed: &str) -> Vec<String> {
        find(entries, typed)
            .into_iter()
            .map(|at| entries[at].title.to_string())
            .collect()
    }

    #[test]
    fn every_word_must_be_somewhere() {
        let list = [entry("Actions", "New chat", "compose"), entry("Chats", "Fix the parser", "")];
        assert_eq!(titles(&list, "chat new"), ["New chat"]);
        assert_eq!(titles(&list, "parser chat"), Vec::<String>::new());
        assert_eq!(titles(&list, "compose"), ["New chat"]);
    }

    #[test]
    fn a_title_that_starts_with_it_leads_and_blocks_stay_together() {
        let list = [
            entry("Actions", "Open project folder", ""),
            entry("Chats", "project notes", ""),
            entry("Actions", "Toggle project list", ""),
        ];
        assert_eq!(
            titles(&list, "project"),
            ["project notes", "Open project folder", "Toggle project list"]
        );
    }

    #[test]
    fn the_settings_search_is_always_last() {
        let mut settings = entry("Settings", "Search settings", "");
        settings.always = true;
        let list = [settings, entry("Actions", "New chat", "")];
        assert_eq!(titles(&list, "new"), ["New chat", "Search settings"]);
        assert_eq!(titles(&list, "zzz"), ["Search settings"]);
    }

    #[test]
    fn nothing_typed_lists_the_first_ones() {
        let list: Vec<Entry> = (0..30).map(|n| entry("Chats", &n.to_string(), "")).collect();
        assert_eq!(find(&list, "  ").len(), IDLE_LIMIT);
    }
}
