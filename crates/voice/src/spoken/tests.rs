//! Today's `spoken-text.test.ts`, case for case.

use super::*;

/// Everything said for a reply that arrives `size` characters at a time.
fn said(reply: &str, size: usize) -> Vec<Piece> {
    let chars: Vec<char> = reply.chars().collect();
    let mut spoken = SpokenText::default();
    let mut out: Vec<Piece> = chars
        .chunks(size)
        .flat_map(|piece| spoken.push(&piece.iter().collect::<String>()))
        .collect();
    out.extend(spoken.flush());
    out
}

fn texts(pieces: &[Piece]) -> Vec<&str> {
    pieces.iter().map(|p| p.text.as_str()).collect()
}

/// A stream can cut anywhere, so every reply is read in several piece sizes.
fn expect_said(reply: &str, expected: &[&str]) {
    for size in [1, 2, 3, 7, 40, reply.chars().count()] {
        assert_eq!(texts(&said(reply, size)), expected, "in pieces of {size}");
    }
}

#[test]
fn says_the_thread_this_was_agreed_on() {
    expect_said(
        "Fixed and committed as `e5941a7`. The account window now shows **one playback result**. \
         A fresh report says **Playing at last check**, not “Playing now.”\n\n\
         Spotify setup uses the same rule.",
        &[
            "Fixed and committed.",
            "The account window now shows one playback result.",
            "A fresh report says Playing at last check, not “Playing now.”",
            "Spotify setup uses the same rule.",
        ],
    );
}

#[test]
fn leaves_out_code_layouts_tables_rules_and_pictures() {
    expect_said(
        "Before.\n\n```aurora-ui\nroot = Stack([a])\n```\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n---\n\
         ![a chart](x.png)\n\n~~~ts\nconst x = 1;\n```\nstill code\n~~~\nAfter.",
        &["Before.", "After."],
    );
}

#[test]
fn says_headings_and_list_items_as_sentences_of_their_own() {
    expect_said(
        "## What changed\n- First item\n- [x] **Second** item, see [the docs](https://a.b/c.html)\n1. Third\n\n> Quoted line\n> goes on",
        &["What changed.", "First item.", "Second item, see the docs.", "Third.", "Quoted line goes on."],
    );
}

#[test]
fn does_not_stop_at_a_full_stop_that_ends_nothing() {
    expect_said(
        "Dr. Smith uses version 3.5 of `a. b`. Then [x. y](z) ends.",
        &["Dr. Smith uses version 3.5 of a. b.", "Then x. y ends."],
    );
}

#[test]
fn joins_a_paragraph_written_over_several_lines() {
    expect_said("One sentence\nover two lines. *Next* one", &["One sentence over two lines.", "Next one."]);
}

#[test]
fn gives_a_sentence_as_soon_as_it_is_complete() {
    let mut spoken = SpokenText::default();
    assert_eq!(texts(&spoken.push("Found it. The same")), ["Found it."]);
    assert_eq!(texts(&spoken.push(" problem.\n\nNext")), ["The same problem."]);
    assert_eq!(texts(&spoken.flush()), ["Next."]);
}

#[test]
fn marks_where_a_part_starts_however_the_text_arrives() {
    let reply = "One. Two.\n\nThree. Four.\n- Five\n## Six\nSeven.";
    for size in [1, 4, reply.len()] {
        let pieces = said(reply, size);
        let starts: Vec<&str> = pieces.iter().filter(|p| p.starts_part).map(|p| p.text.as_str()).collect();
        assert_eq!(starts, ["One.", "Three.", "Five.", "Six.", "Seven."], "in pieces of {size}");
    }
}

#[test]
fn never_gives_code_away_while_its_block_is_still_open() {
    let mut spoken = SpokenText::default();
    assert!(spoken.push("```js\nlet a. b. c.\n").is_empty());
    assert!(spoken.flush().is_empty());
}

#[test]
fn cuts_a_sentence_that_never_ends() {
    let pieces = said(&format!("{}end", "word ".repeat(120)), 9);
    assert!(pieces.len() > 1);
    assert_eq!(texts(&pieces).join(" ").split(' ').count(), 121);
}

#[test]
fn keeps_names_with_underscores_and_drops_marks_addresses_and_pictographs() {
    assert_eq!(plain_words("**Read** `file_read` _now_ ✅ https://a.b/c"), "Read file_read now link");
    assert_eq!(plain_words("**`e5941a7`**"), "");
}

#[test]
fn does_not_spell_out_a_title_in_capitals() {
    assert_eq!(spoken_title("APPLY ONE RULE"), "Apply one rule.");
    assert_eq!(spoken_title("Fix the API"), "Fix the API.");
    assert_eq!(spoken_title("API"), "API.");
}
