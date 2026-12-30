//! A file changed on disk under unsaved text: the two, side by side.

use aurora_theme::{Role, TextRole};
use aurora_theme as theme;
use gpui_kit::component::diff::{Diff, DiffFile, DiffMode, DiffState};
use gpui_kit::*;

/// The patch from the file on disk (left) to the text here (right).
pub fn patch(name: &str, theirs: &str, mine: &str) -> String {
    let theirs = theirs.replace("\r\n", "\n");
    let diff = similar::TextDiff::from_lines(theirs.as_str(), mine);
    diff.unified_diff()
        .context_radius(3)
        .header(&format!("a/{name}"), &format!("b/{name}"))
        .to_string()
}

pub(super) struct Compare {
    state: Entity<DiffState>,
}

impl Compare {
    /// `None` when the two cannot be shown as a patch.
    pub fn new(name: &str, theirs: &str, mine: &str, cx: &mut App) -> Option<Self> {
        let files = DiffFile::parse(&patch(name, theirs, mine)).ok()?;
        Some(Self {
            state: cx.new(|cx| DiffState::new(files, cx).with_mode(DiffMode::Split)),
        })
    }

    pub fn view(&self, cx: &App) -> AnyElement {
        let t = theme::get(cx);
        let side = |words: &'static str| div().flex_1().px(t.space.s3).child(words);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .py(t.space.s1)
                    .border_b_1()
                    .border_color(t.color.border)
                    .text_role(Role::Quiet, cx)
                    .text_color(t.color.text_muted)
                    .child(side("The file on disk"))
                    .child(side("Your text")),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(Diff::new(&self.state).h(relative(1.))),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::patch;

    #[test]
    fn the_patch_goes_from_the_disk_to_your_text() {
        let patch = patch("a.txt", "one\r\ntwo\r\n", "one\nTWO\n");
        assert!(patch.contains("-two") && patch.contains("+TWO"), "{patch}");
        assert!(patch.starts_with("--- a/a.txt\n+++ b/a.txt\n"), "{patch}");
    }
}
