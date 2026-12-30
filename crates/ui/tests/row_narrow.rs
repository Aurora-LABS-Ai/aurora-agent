//! A settings row with a wide control in a narrow page: the words keep their
//! room and the control goes under them.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    div, px, size, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, TestAppContext, Window,
};

struct Page {
    width: f32,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let control = div()
            .debug_selector(|| "control".into())
            .w(px(300.))
            .h(px(20.));
        let words = ui::row("Chat line height")
            .hint("How far apart the lines of a reply are.")
            .control(control);
        div()
            .debug_selector(|| "page".into())
            .w(px(self.width))
            .child(ui::section("Text").row(words))
            .text_role(Role::Name, cx)
    }
}

fn control_and_page(
    cx: &mut TestAppContext,
    width: f32,
) -> (gpui_kit::Bounds<gpui_kit::Pixels>, gpui_kit::Bounds<gpui_kit::Pixels>) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let page = cx.new(|_| Page { width });
        Root::new(page, window, cx)
    });
    cx.simulate_resize(size(px(1000.), px(600.)));
    cx.update(|window, cx| window.render_frame(cx));
    cx.run_until_parked();
    (
        cx.debug_bounds("control").expect("the control"),
        cx.debug_bounds("page").expect("the page"),
    )
}

#[gpui_kit::test]
fn a_wide_control_goes_under_the_words_and_stays_inside(cx: &mut TestAppContext) {
    let mut app = cx.clone();
    let (narrow, page) = control_and_page(&mut app, 420.);
    assert!(narrow.right() <= page.right(), "{narrow:?} {page:?}");
    // Under the words: it starts where they do.
    assert!(narrow.left() - page.left() < px(40.), "{narrow:?} {page:?}");
    let mut app = cx.clone();
    let (wide, page) = control_and_page(&mut app, 900.);
    assert!(page.right() - wide.right() < px(40.), "beside the words: {wide:?} {page:?}");
}
