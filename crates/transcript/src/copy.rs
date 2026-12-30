//! The copy button under a message, on a code block, and on a command and what
//! it printed.

use std::rc::Rc;

use aurora_theme as theme;
use gpui_kit::component::Icon;
use gpui_kit::*;

/// Asked for at the click, so what is still being printed is copied as far as
/// it has come.
pub(crate) type Words = Rc<dyn Fn() -> String>;

/// Shows a check after a copy until the pointer leaves, so no timer is needed.
pub(crate) fn copy_button(
    key: SharedString,
    text: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    button(key, Rc::new(move || text.to_string()), window, cx)
}

/// The same button where no window is at hand, named when the pointer rests on
/// it: a command has two, and they copy different things.
#[derive(IntoElement)]
pub(crate) struct Copy {
    pub key: SharedString,
    pub name: &'static str,
    pub words: Words,
}

impl RenderOnce for Copy {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = self.key.clone();
        button(self.key, self.words, window, cx)
            .debug_selector(move || key.to_string())
            .tooltip(aurora_ui::tooltip(self.name))
    }
}

fn button(key: SharedString, words: Words, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let copied = window.use_keyed_state(key.clone(), cx, |_, _| false);
    let done = *copied.read(cx);
    let t = theme::get(cx);
    let (color, control, radius) = (t.color, t.control, t.radius);
    let icon = if done {
        "icons/check.svg"
    } else {
        "icons/copy.svg"
    };
    let reset = copied.clone();

    div()
        .id(key)
        .size(control.sm.height)
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius.sm)
        .text_color(color.text_subtle)
        .cursor_pointer()
        .hover(|this| this.bg(color.hover).text_color(color.text))
        .child(Icon::empty().path(icon).size(control.sm.icon))
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(words()));
            copied.update(cx, |done, cx| {
                *done = true;
                cx.notify();
            });
        })
        .on_hover(move |hovered, _, cx| {
            if !*hovered {
                reset.update(cx, |done, cx| {
                    if std::mem::take(done) {
                        cx.notify();
                    }
                });
            }
        })
}
