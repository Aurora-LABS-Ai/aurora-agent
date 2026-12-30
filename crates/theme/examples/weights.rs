//! How wide Windows draws one line at 400, 500 and 600 in each font: where two
//! widths are equal, the two weights are the same face. No window.
//!
//! `cargo run --example weights`

use aurora_theme as theme;
use gpui_kit::*;

const LINE: &str = "Waiting for the Mmmm 0123456789";

fn main() {
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        theme::init(cx, theme::Appearance::Dark);
        let system = WindowTextSystem::new(cx.text_system().clone());
        let size = theme::get(cx).roles.get(theme::Role::Section).size;
        for name in [theme::SYSTEM_UI_FONT, "Arial", "Segoe UI", "Geist", "Inter"] { // theme-exempt: the fonts under test
            let wide = |weight: FontWeight| {
                let mut face = font(name);
                face.weight = weight;
                let run = TextRun {
                    len: LINE.len(),
                    font: face,
                    color: theme::get(cx).color.text,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                system.shape_line(LINE.into(), size, &[run], None).width
            };
            println!(
                "{name}: 400 {:?}, 500 {:?}, 600 {:?}",
                wide(theme::get(cx).roles.get(theme::Role::Name).weight),
                wide(FontWeight(500.0)), // theme-exempt: the weight under test
                wide(theme::get(cx).roles.get(theme::Role::Section).weight)
            );
        }
        cx.quit();
    });
}
