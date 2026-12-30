//! The tab row in each state: all fits, at the start, in the middle, at the
//! end. Made-up names, Alvan's look.
//!
//! `cargo run --example tab_row -- [--light]`

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

const NAMES: [&str; 8] = [
    "Default instructions for every project",
    "Careful review of security changes",
    "Writing release notes for customers",
    "Refactoring without changing behaviour",
    "Explaining the code to a new person",
    "Database migrations and their rollbacks",
    "Design work on the settings pages",
    "Less talk, more doing, short answers",
];

struct Page;

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let row = |id: &'static str, count: usize, chosen: usize| {
            ui::tabs(id, NAMES[..count].iter().map(|n| (*n, *n)), NAMES[chosen])
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(t.space.s6)
            .p(t.space.s6)
            .bg(t.color.conversation)
            .text_color(t.color.text)
            .font_family(t.ui_font.clone())
            .child(row("fits", 2, 0))
            .child(row("start", 8, 0))
            .child(row("middle", 8, 4))
            .child(row("end", 8, 7))
    }
}

fn main() {
    let light = std::env::args().any(|a| a == "--light");
    gpui_kit::application().with_assets(ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        let mut settings = theme::get(cx).settings.clone();
        settings.ui_font = "Arial".into(); // theme-exempt: Alvan's own look, for pictures
        settings.outlines = true;
        theme::apply(cx, &settings);
        let options = WindowOptions {
            focus: false,
            // Off the screen, so a look at it covers nothing: captures still work.
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(-theme::WINDOW_WIDTH * 4.0, theme::WINDOW_MIN_HEIGHT / 8.0),
                size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_MIN_HEIGHT * 0.7),
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| Page)).detach();
    });
}
