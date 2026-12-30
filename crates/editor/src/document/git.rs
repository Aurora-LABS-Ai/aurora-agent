//! Marks beside the lines that differ from what git has, as the editor shows
//! them while you type.

use std::time::Duration;

use gpui_kit::component::input::GutterDecorationCollection;
use gpui_kit::*;
use serde_json::json;

use super::{agent, Content, Document};
use crate::changes;

/// Typing has paused long enough to compare again.
const SETTLE: Duration = Duration::from_millis(300); // theme-exempt: not motion

#[derive(Default)]
pub struct Git {
    /// The project's folder. Without it there are no marks.
    pub root: Option<String>,
    /// What git holds for this file, with `\n` line endings.
    base: Option<std::sync::Arc<str>>,
    marks: Option<GutterDecorationCollection>,
    task: Option<Task<()>>,
}

/// The path inside the project, with `/`, or `None` for a file outside it.
fn inside(path: &str, root: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let root = format!("{}/", root.replace('\\', "/").trim_end_matches('/'));
    let head = path.get(..root.len())?;
    head.eq_ignore_ascii_case(&root)
        .then(|| path[root.len()..].to_string())
}

impl Document {
    /// Ask git for its version of the file, then mark.
    pub(crate) fn git_read(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.git.root.clone() else {
            return;
        };
        let Some(file) = inside(&self.path, &root) else {
            return;
        };
        let host = self.host.clone();
        let asked = cx.background_spawn(async move {
            let args = json!({
                "workspacePath": root, "filePath": file, "staged": false, "oldPath": null
            });
            // No repository, or a file git does not know: no marks.
            let answer = host.call("git_get_file_versions", args).await.ok()?;
            let base = answer.get("originalContent")?.as_str()?;
            (!base.is_empty()).then(|| std::sync::Arc::<str>::from(base.replace("\r\n", "\n")))
        });
        self.git.task = Some(cx.spawn(async move |this, cx| {
            let base = asked.await;
            let _ = this.update(cx, |this, cx| {
                this.git.base = base;
                this.git_mark(Duration::ZERO, cx);
            });
        }));
    }

    /// The text changed: compare again once it settles.
    pub(super) fn git_changed(&mut self, cx: &mut Context<Self>) {
        if self.git.base.is_some() {
            self.git_mark(SETTLE, cx);
        }
    }

    fn git_mark(&mut self, after: Duration, cx: &mut Context<Self>) {
        self.git.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let Ok(Some((base, rope))) = this.update(cx, |this, cx| {
                let rope = this.text()?.editor.read(cx).text().clone();
                let base = this.git.base.clone();
                if base.is_none() {
                    if let Some(marks) = &this.git.marks {
                        marks.clear(cx);
                    }
                }
                Some((base?, rope))
            }) else {
                return;
            };
            let text = rope.clone();
            let changed = cx
                .background_spawn(async move { changes::lines(&base, &text.to_string()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Content::Text(text) = &this.content else {
                    return;
                };
                let marks = agent::gutter(&rope, changed, cx);
                match &this.git.marks {
                    Some(collection) => collection.set(marks, cx),
                    None => {
                        this.git.marks = Some(text.editor.clone().update(cx, |state, cx| {
                            state.create_gutter_decorations_collection(marks, cx)
                        }));
                    }
                }
            });
        }));
    }

    /// The rows marked as changed since git, for tests.
    #[cfg(test)]
    pub(crate) fn git_rows(&self, cx: &App) -> Vec<usize> {
        use gpui_kit::component::input::RopeExt as _;
        let (Content::Text(text), Some(marks)) = (&self.content, &self.git.marks) else {
            return Vec::new();
        };
        let rope = text.editor.read(cx).text().clone();
        marks
            .get_ranges(cx)
            .into_iter()
            .map(|r| rope.offset_to_position(r.start).line as usize)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_files_inside_the_project_are_asked_about() {
        assert_eq!(
            super::inside("D:\\Demo\\src\\a.rs", "d:/demo/"),
            Some("src/a.rs".into())
        );
        assert_eq!(super::inside("E:/x/a.rs", "D:/demo"), None);
    }
}
