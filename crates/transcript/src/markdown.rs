//! How a reply's Markdown looks: today's `12-markdown.css`, said to the Kit.

use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::base::text::{
    markdown_ast, MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
    TextViewStyle,
};
use gpui_kit::base::text::TextView;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use std::sync::{Arc, Mutex, PoisonError};
use std::rc::Rc;

use crate::copy::copy_button;
use crate::table::Tables;
use crate::view::TranscriptView;

use aurora_ui::CODE_BLOCK;

/// The window's rem, so a pixel gap can be given where the Kit wants rems.

/// The extensions of one reply. Made once per row and cloned, so the Markdown
/// is not parsed again on every frame.
pub(crate) fn extensions(chat_id: &str, row_id: &str, around: Arc<Mutex<Around>>) -> MarkdownExtensions {
    MarkdownExtensions::default()
        .plugin(CodeBlocks {
            row: SharedString::from(row_id.to_string()),
            chat: SharedString::from(chat_id.to_string()),
            around,
        })
        .plugin(Tables {
            row: SharedString::from(row_id.to_string()),
            chat: SharedString::from(chat_id.to_string()),
        })
}

/// Where a reply is being drawn, as it is this frame; a layout block needs it.
#[derive(Default)]
pub(crate) struct Around {
    pub width: Pixels,
    /// The turn is still being written.
    pub live: bool,
    pub source: SharedString,
    /// Hold the view before a click makes the block grow.
    pub view: Option<WeakEntity<TranscriptView>>,
    /// Layout blocks are drawn (`transcriptReplyLayout`); off, they are code.
    pub layout: bool,
}

/// Today's code block: a header with the language, wrap and copy, then the code.
struct CodeBlocks {
    chat: SharedString,
    around: Arc<Mutex<Around>>,
    row: SharedString,
}

struct Code {
    language: SharedString,
    code: SharedString,
    /// The code as a fence of its own, for the text view that draws it.
    fenced: SharedString,
}

/// A fence longer than any run of backticks inside the code.
fn fence(language: &str, code: &str) -> String {
    let longest = code
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let ticks = "`".repeat(longest.max(2) + 1);
    format!("{ticks}{language}\n{code}\n{ticks}")
}

impl CodeBlocks {
    /// A reply-layout fence, drawn by `aurora-reply-layout`. Its settings are
    /// kept under chat, item and where the fence starts: the same live and
    /// reopened.
    fn layout(&self, node: &MarkdownNode, block: &Code, window: &mut Window, cx: &mut App) -> AnyElement {
        let range = node.source_range();
        let start = range.as_ref().map_or(0, |range| range.start);
        let (width, live, view, open) = {
            let around = self.around.lock().unwrap_or_else(PoisonError::into_inner);
            let fence = range.and_then(|range| around.source.get(range));
            (
                around.width,
                around.live,
                around.view.clone(),
                fence.is_some_and(|fence| !is_closed(fence)),
            )
        };
        let id = SharedString::from(format!("{}:{}:{start}", self.chat, self.row));
        let chat = self.chat.clone();
        let inline: aurora_reply_layout::Inline =
            Rc::new(move |words, _, cx| crate::inline::inline(&chat, words, cx));
        let space = theme::get(cx).space;
        let drawn = aurora_reply_layout::view(
            id,
            &block.language,
            &block.code,
            live && open,
            width,
            &inline,
            window,
            cx,
        );
        div()
            .w_full()
            .min_w_0()
            .pb(space.s3)
            .debug_selector(|| "reply-layout".into())
            .when_some(view, |this, view| {
                this.on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    view.update(cx, |view, _| view.freeze()).ok();
                })
            })
            .child(drawn)
            .into_any_element()
    }
}

/// The fence's closing line has arrived.
fn is_closed(fence: &str) -> bool {
    let mut lines = fence.trim_end().lines();
    let Some(first) = lines.next() else { return false };
    let mark = if first.trim_start().starts_with('~') { "~~~" } else { "```" };
    lines.last().is_some_and(|last| last.trim_start().starts_with(mark))
}

impl MarkdownPlugin for CodeBlocks {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        CODE_BLOCK
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        _cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Code(code) = node else {
            return None;
        };
        let language = code.lang.clone().unwrap_or_default();
        let fenced = fence(&language, &code.value);
        let data = Code {
            language: language.into(),
            code: code.value.clone().into(),
            fenced: fenced.clone().into(),
        };
        Some(
            MarkdownNode::new(CODE_BLOCK, data)
                .text(code.value.clone())
                .markdown(fence(&code.lang.clone().unwrap_or_default(), &code.value)),
        )
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(block) = node.data::<Code>() else {
            return div().into_any_element();
        };
        let drawn_as_layout = self.around.lock().unwrap_or_else(PoisonError::into_inner).layout;
        if drawn_as_layout && aurora_reply_layout::handles(&block.language) {
            return self.layout(node, block, window, cx);
        }
        let start = node.source_range().map_or(0, |range| range.start);
        let key = format!("{}:{start}", self.row);
        let wrap = window.use_keyed_state(SharedString::from(format!("wrap:{key}")), cx, |_, _| {
            false
        });
        let wrapped = *wrap.read(cx);

        let t = theme::get(cx);
        let color = t.color;
        let (space, radius, control) = (t.space, t.radius, t.control);
        let mut code = StyleRefinement::default()
            .bg(color.transparent)
            .border_0()
            .rounded(radius.none)
            .px(space.s4)
            .py(space.s3)
            .text_role(Role::Code, cx)
            .line_height(relative(theme::LINE_BODY));
        if !wrapped {
            code.overflow.x = Some(Overflow::Scroll);
            code = code.whitespace_nowrap();
        }
        let style = TextViewStyle::default()
            .with_foreground(color.text)
            .with_selection(color.selection)
            .with_code_background(color.transparent)
            .with_code_block(code)
            .with_dark(t.appearance.is_dark());

        let language = if block.language.is_empty() {
            SharedString::from("text")
        } else {
            block.language.clone()
        };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(space.s2)
            .pl(space.s4)
            .pr(space.s2h)
            .py(space.s1h)
            .border_b_1()
            .border_color(color.code_border)
            .bg(color.border_subtle)
            .rounded_tl(radius.xl)
            .rounded_tr(radius.xl)
            .child(
                div()
                    .text_role(Role::Quiet, cx)
                    .text_color(color.text_subtle)
                    .child(language),
            )
            .child(
                div()
                    .flex()
                    .gap(space.half)
                    .child(
                        div()
                            .id(SharedString::from(format!("wrap-btn:{key}")))
                            .h(control.sm.height)
                            .px(space.s1h)
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(radius.sm)
                            .text_role(Role::Quiet, cx)
                            .text_color(color.text_subtle)
                            .when(wrapped, |this| this.text_color(color.text))
                            .cursor_pointer()
                            .hover(|this| this.bg(color.hover).text_color(color.text))
                            .child("Wrap")
                            .on_click(move |_, _, cx| {
                                wrap.update(cx, |wrapped, cx| {
                                    *wrapped = !*wrapped;
                                    cx.notify();
                                })
                            }),
                    )
                    .child(copy_button(
                        SharedString::from(format!("copy:{key}")),
                        block.code.clone(),
                        window,
                        cx,
                    )),
            );

        div()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .rounded(radius.xl)
            .border_1()
            .border_color(color.outline)
            .bg(color.code_surface)
            .child(header)
            .child(
                TextView::markdown(
                    SharedString::from(format!("code:{key}")),
                    block.fenced.clone(),
                )
                .style(style)
                // An empty action row: the inner view must not label the code a
                // second time.
                .code_block_actions(|_, _, _| Empty)
                .on_link_click({
                    let chat = self.chat.clone();
                    move |href, _, window, cx| crate::links::open(&chat, href, window, cx)
                })
                .selectable(true),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::fence;

    #[test]
    fn the_fence_is_longer_than_any_backticks_in_the_code() {
        assert!(fence("rust", "let a = 1;").starts_with("```rust\n"));
        assert!(fence("md", "```\nx\n```").starts_with("````md\n"));
    }
}
