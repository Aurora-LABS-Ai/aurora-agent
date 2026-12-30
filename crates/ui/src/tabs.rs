//! Underline tabs: which part of a page you see. Arrow keys move between them.

use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::base::{Tab, Tabs};
use gpui_kit::*;

type Pick = std::rc::Rc<dyn Fn(SharedString, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct TabStrip {
    id: ElementId,
    tabs: Vec<(SharedString, SharedString)>,
    chosen: SharedString,
    pick: Option<Pick>,
    on: Option<Hsla>,
}

/// `tabs("part", [("general", "General"), ("chat", "Chat")], "general")`
pub fn tabs<V: Into<SharedString>, L: Into<SharedString>>(
    id: impl Into<ElementId>,
    tabs: impl IntoIterator<Item = (V, L)>,
    chosen: impl Into<SharedString>,
) -> TabStrip {
    TabStrip {
        id: id.into(),
        tabs: tabs
            .into_iter()
            .map(|(v, l)| (v.into(), l.into()))
            .collect(),
        chosen: chosen.into(),
        pick: None,
        on: None,
    }
}

impl TabStrip {
    /// The colour the row sits on (a card), for its fade when it scrolls.
    pub fn on(mut self, color: Hsla) -> Self {
        self.on = Some(color);
        self
    }

    pub fn on_change(
        mut self,
        pick: impl Fn(SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.pick = Some(std::rc::Rc::new(pick));
        self
    }
}

impl RenderOnce for TabStrip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme::get(cx);
        let color = t.color;
        let count = self.tabs.len();
        let base = self.id.clone();
        let chosen = self
            .tabs
            .iter()
            .position(|(value, _)| *value == self.chosen)
            .unwrap_or(0);
        let labels: Vec<SharedString> = self.tabs.iter().map(|(_, label)| label.clone()).collect();
        let tabs = self
            .tabs
            .into_iter()
            .enumerate()
            .map(|(at, (value, label))| {
                let on = value == self.chosen;
                let pick = self.pick.clone();
                let tab = Tab::new((base.clone(), SharedString::from(at.to_string())))
                    .selected(on)
                    .set_position(at + 1, count)
                    .accessibility_label(label.clone())
                    .flex_none()
                    .debug_selector({
                        let value = value.clone();
                        move || format!("tab-{value}")
                    })
                    .py(t.space.s2)
                    .border_b(theme::stroke::THICK)
                    .border_color(if on { color.text } else { color.transparent })
                    .text_role(Role::Strong, cx)
                    .line_height(relative(theme::LINE_CLIP))
                    .text_color(if on { color.text } else { color.text_subtle })
                    .cursor_pointer()
                    .hover(move |s| s.text_color(color.text))
                    .focus_visible(move |s| s.text_color(color.text).border_color(color.focus))
                    .child(label);
                match pick {
                    Some(pick) => {
                        tab.on_click(move |_, window, cx| pick(value.clone(), window, cx))
                    }
                    None => tab,
                }
            })
            .collect::<Vec<_>>();
        // A row that does not fit scrolls, with arrows (`scroll_row`).
        let row = crate::scroll_row((base.clone(), "scroll"))
            .gap(t.space.s5)
            .show(chosen, labels)
            .children(tabs);
        let row = match self.on {
            Some(color) => row.on(color),
            None => row,
        };
        Tabs::new(self.id)
            .flex()
            .w_full()
            .min_w_0()
            .border_b(theme::stroke::HAIRLINE)
            .border_color(color.border)
            .child(row)
    }
}
