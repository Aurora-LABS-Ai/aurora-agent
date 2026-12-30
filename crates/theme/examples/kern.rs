//! Does asking for `kern` change what DirectWrite draws? Widths of one line,
//! with GPUI's own feature list and with [`aurora_theme::font_features`].
//! Opens no window.
//!
//! `cargo run --example kern`

use aurora_theme as theme;
use gpui_kit::*;

fn main() {
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        theme::init(cx, theme::Appearance::Dark);
        let system = WindowTextSystem::new(cx.text_system().clone());
        let size = theme::get(cx).roles.get(theme::Role::Name).size;
        let width = |family: &'static str, features: FontFeatures| {
            let text = SharedString::from("AVATAR To Type");
            let run = TextRun {
                len: text.len(),
                font: Font {
                    features,
                    ..font(family)
                },
                color: theme::get(cx).color.text,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            system.shape_line(text, size, &[run], None).width
        };
        for family in [theme::SYSTEM_UI_FONT, "Geist"] {
            println!(
                "{family} at {size:?}: without kern {:?}, with kern {:?}",
                width(family, FontFeatures::default()),
                width(family, theme::font_features()),
            );
        }
        cx.quit();
    });
}
