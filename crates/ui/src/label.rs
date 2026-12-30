//! One line of text that ends in "…" when it does not fit: the only shape a
//! name, title or path should be clipped with.
//!
//! The clip box is the line box. A box of exactly the text size cuts the tails
//! off "g", "p", "q", "y" and "j": Segoe UI needs 1.33 times the size.

use aurora_theme as theme;
use gpui_kit::*;

/// A path written out in full that may wrap: a line may end after any of its
/// separators. Left alone, the only place offered is after "C:", which puts
/// the drive on a line of its own. For what is read, never for what is copied.
pub fn path_words(path: &str) -> String {
    // A zero-width space: nothing is drawn, a line may end there.
    path.replace('\\', "\\\u{200b}").replace('/', "/\u{200b}")
}

#[cfg(test)]
mod tests {
    // By name: `super::*` carries a `test` macro that recurses.
    use super::path_words;
    use gpui_kit::{font, px, LineFragment, TestAppContext};

    /// Where the wrapper ends the lines of a long path in a narrow box.
    #[gpui_kit::test]
    fn a_long_path_breaks_after_a_separator(cx: &mut TestAppContext) {
        let path = "C:\\Users\\made-up\\AppData\\Local\\Temp\\scratchpad\\data\\logs\\aurora.log";
        let shown = path_words(path);
        assert_eq!(shown.replace('\u{200b}', ""), path);
        let ends: Vec<usize> = cx.update(|cx| {
            cx.text_system()
                .line_wrapper(font("Arial"), px(14.)) // theme-exempt: a test's own face
                .wrap_line(&[LineFragment::text(&shown)], px(200.), Default::default()) // theme-exempt: a test box
                .map(|boundary| boundary.ix)
                .collect()
        });
        assert!(!ends.is_empty(), "it must wrap for this to say anything");
        for at in ends {
            assert!(shown[..at].ends_with('\u{200b}'), "broke at {:?}", &shown[..at]);
        }
    }
}

/// `ui::label(name)`, in a flex row: it takes the room that is left.
pub fn label(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .truncate()
        .line_height(relative(theme::LINE_CLIP))
        .child(text.into())
}
