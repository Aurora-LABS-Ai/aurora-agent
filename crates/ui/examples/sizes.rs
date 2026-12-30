//! Every control beside a 14 px name, so their letters can be measured.
//!
//! `cargo run --example sizes`

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::input::InputState;
use gpui_kit::*;

struct Page {
    pick: Entity<ui::SelectState<ui::Choices>>,
    open: Entity<ui::SelectState<ui::Choices>>,
    field: Entity<InputState>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let name = || div().text_size(t.roles.get(theme::Role::Name).size).child("x name");
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(t.space.s4)
            .p(t.space.s5)
            .bg(t.color.conversation)
            .text_color(t.color.text)
            .font_family(t.ui_font.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space.s4)
                    .child(name())
                    .child(ui::select(&self.pick).width(theme::MENU_WIDTH))
                    .child(ui::button("b", "x button", ui::ButtonKind::Secondary, cx))
                    .child(ui::segmented("s", "Position", [("a", "x top"), ("b", "x bottom")], "a")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space.s4)
                    .child(name())
                    .child(ui::field(&self.field).width(theme::MENU_WIDTH))
                    .child(ui::tabs("t", [("a", "x tab")], "a"))
                    .child(ui::badge("x badge 12", ui::Tone::Neutral, cx)),
            )
            .child(ui::inline_error("x an error message", cx))
            .child(name())
            .child(ui::select(&self.open).width(theme::MENU_WIDTH))
    }
}

fn main() {
    gpui_kit::application().with_assets(ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, theme::Appearance::Dark);
        let options = WindowOptions {
            focus: false,
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(-theme::WINDOW_WIDTH * 4.0, theme::WINDOW_MIN_HEIGHT / 8.0),
                size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_MIN_HEIGHT),
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            let choices = || {
                [
                    ui::Choice::new("a", "x Phonon-2 live dictation").meta("English \u{00b7} CrispASR"),
                    ui::Choice::new("b", "x Quantum Speech").meta("English, Hindi \u{00b7} processor only"),
                ]
            };
            let pick = ui::select_state(choices(), "a", false, window, cx);
            let open = ui::select_state(choices(), "a", false, window, cx);
            let field = cx.new(|cx| InputState::new(window, cx).default_value("x typed text"));
            let page = cx.new(|_| Page { pick, open: open.clone(), field });
            // The list is opened for the picture.
            let focus = open.focus_handle(cx);
            window
                .spawn(cx, async move |cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(700)) // theme-exempt: scripted example
                        .await;
                    let _ = cx.update(|window, cx| {
                        focus.focus(window, cx);
                        window.dispatch_keystroke(Keystroke::parse("enter").expect("a key"), cx);
                    });
                })
                .detach();
            page
        })
        .detach();
    });
}
