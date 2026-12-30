//! A press belongs to what was pressed. A clickable row shows its press with
//! `.active(..)`; a plain `div` control inside it takes [`own_press`], or the
//! row would light up with it. The Kit's buttons already do this.
//!
//! Hover is left alone: the row stays hovered while the pointer is on its
//! control, which is what keeps controls that show on hover from blinking.

use gpui_kit::{InteractiveElement, MouseButton};

/// Pressing this does not press what it lies in.
pub fn own_press<E: InteractiveElement>(element: E) -> E {
    element.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
}

#[cfg(test)]
mod tests {
    // By name: a glob would bring a `test` macro that recurses.
    use super::own_press;
    use crate::{icon_button, nav_item, select, select_state, Choice, Name};
    use aurora_theme as theme;
    use gpui_kit::component::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        div, point, px, size, AppContext as _, Background, Context, Hsla, InteractiveElement as _,
        IntoElement, Modifiers, MouseButton, ParentElement as _, Pixels, Point, Render,
        StatefulInteractiveElement as _, Styled as _, TestAppContext, VisualTestContext, Window,
    };

    struct Page(gpui_kit::Entity<crate::SelectState<crate::Choices>>);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let t = theme::get(cx);
            let (row, inner) = (t.color.danger, t.color.accent);
            let size = t.control.sm;
            div()
                .flex()
                .flex_col()
                .items_start()
                .child(
                    // A row that keeps the keyboard where it was, as the chat
                    // list's do: it must still show its own press.
                    div()
                        .id("row")
                        .debug_selector(|| "row".into())
                        .flex()
                        .items_center()
                        .w(px(300.)) // theme-exempt: test window
                        .h(px(40.)) // theme-exempt: test window
                        .active(move |s| s.bg(row))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .child(
                            own_press(div().id("own"))
                                .debug_selector(|| "own".into())
                                .size(px(20.)) // theme-exempt: test window
                                .active(move |s| s.bg(inner)),
                        )
                        .child(
                            div()
                                .debug_selector(|| "kit".into())
                                .child(icon_button("kit", Name::Pin, "Pin", size, cx)),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "nav".into())
                        .w(px(300.)) // theme-exempt: test window
                        .child(nav_item("nav", Name::Pin, "Look", false, cx)),
                )
                .child(div().debug_selector(|| "select".into()).child(select(&self.0)))
        }
    }

    fn open(cx: &mut TestAppContext) -> &mut VisualTestContext {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(cx, theme::Appearance::Dark);
        });
        let (_, cx) = cx.add_window_view(|window, cx| {
            let state = select_state([Choice::new("a", "Auto")], "a", false, window, cx);
            let page = cx.new(|_| Page(state));
            Root::new(page, window, cx)
        });
        cx.simulate_resize(size(px(600.), px(400.))); // theme-exempt: test window
        frames(cx);
        cx
    }

    fn frames(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.update(|window, cx| window.render_frame(cx));
            cx.run_until_parked();
        }
    }

    fn painted(cx: &mut VisualTestContext, color: Hsla) -> bool {
        cx.update(|window, _| {
            window
                .painted_quads()
                .iter()
                .any(|quad| quad.background == Background::from(color))
        })
    }

    /// Holds the button down at `at`, says whether `color` is on screen.
    fn held(cx: &mut VisualTestContext, at: Point<Pixels>, color: Hsla) -> bool {
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        frames(cx);
        let shown = painted(cx, color);
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        frames(cx);
        shown
    }

    fn colors(cx: &mut VisualTestContext) -> theme::Colors {
        cx.update(|_, cx| theme::get(cx).color)
    }

    fn middle(cx: &mut VisualTestContext, name: &'static str) -> Point<Pixels> {
        cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}")).center()
    }

    #[gpui_kit::test]
    fn a_press_on_a_control_in_a_row_does_not_press_the_row(cx: &mut TestAppContext) {
        let cx = open(cx);
        let color = colors(cx);
        let row = cx.debug_bounds("row").expect("the row");
        let bare = point(row.right() - px(5.), row.center().y); // theme-exempt: test window
        assert!(held(cx, bare, color.danger), "the row shows its own press");
        let own = middle(cx, "own");
        assert!(held(cx, own, color.accent), "the control shows its press");
        assert!(!held(cx, own, color.danger), "and the row does not");
        let kit = middle(cx, "kit");
        assert!(!held(cx, kit, color.danger), "nor for a Kit button");
    }

    #[gpui_kit::test]
    fn a_page_row_and_a_closed_drop_down_answer_the_press(cx: &mut TestAppContext) {
        let cx = open(cx);
        let color = colors(cx);
        let nav = middle(cx, "nav");
        assert!(held(cx, nav, color.press), "the page list's row");
        let select = middle(cx, "select");
        assert!(held(cx, select, color.field.blend(color.press)), "the drop-down");
    }
}
