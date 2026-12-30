//! A long list and a wide line, each with the shared bar; the Kit's own bar on
//! a second list beside it. Made up.
//!
//! `cargo run --example scroll -- [--light]`

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::*;

struct Page {
    ours: UniformListScrollHandle,
    kits: UniformListScrollHandle,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let list = |id: &'static str, handle: &UniformListScrollHandle| {
            uniform_list(id, 80, |range, _, _| {
                range.map(|n| div().h(px(24.)).child(format!("A made-up chat, number {n}"))).collect::<Vec<_>>() // theme-exempt: made-up rows
            })
            .track_scroll(handle)
            .size_full()
        };
        div()
            .size_full()
            .flex()
            .gap(t.space.s6)
            .p(t.space.s6)
            .bg(t.color.conversation)
            .text_color(t.color.text)
            .font_family(t.ui_font.clone())
            .child(div().relative().flex_1().child(list("ours", &self.ours)).child(ui::scroll_bars("ours-bar", &self.ours)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .child(list("kits", &self.kits))
                    .child(div().absolute().top_0().bottom_0().right_0().w(theme::SCROLLBAR_WIDTH).child(Scrollbar::vertical(&self.kits))),
            )
    }
}

fn main() {
    let light = std::env::args().any(|a| a == "--light");
    gpui_kit::application().with_assets(ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        let options = WindowOptions {
            focus: false,
            window_bounds: Some(WindowBounds::centered(None, size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_MIN_HEIGHT * 0.7), cx)),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |_, cx| {
            cx.new(|_| Page { ours: UniformListScrollHandle::new(), kits: UniformListScrollHandle::new() })
        })
        .detach();
    });
}
