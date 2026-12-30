//! With outlines off only the fills tell page, card and control apart, so the
//! steps between them are measured here, at every end of the contrast setting.

use aurora_theme::{Appearance, Mode, Settings, Theme, Windows, OUTLINE_FREE_STEP};
use gpui_kit::{Hsla, Rgba};

/// `top` painted over an opaque `under`, as one value from 0 to 255.
fn over(top: Hsla, under: f32) -> f32 {
    let t = Rgba::from(top);
    (t.r + t.g + t.b) / 3.0 * 255.0 * t.a + under * (1.0 - t.a)
}

fn build(mode: Mode, contrast: Option<f32>, outlines: bool) -> Theme {
    let mut settings = Settings {
        mode,
        outlines,
        ..Settings::default()
    };
    if let Some(contrast) = contrast {
        settings.dark.contrast = contrast;
        settings.light.contrast = contrast;
    }
    let windows = Windows {
        appearance: Appearance::Dark,
        reduce_motion: false,
    };
    Theme::build(&settings, windows)
}

#[test]
fn page_card_and_control_stand_apart_without_lines() {
    for mode in [Mode::Dark, Mode::Light] {
        for contrast in [None, Some(0.0), Some(100.0)] {
            let c = build(mode, contrast, false).color;
            let page = over(c.conversation, 0.0);
            let at = |top: Hsla| over(top, page);
            for (name, surface) in [("card", c.card), ("message box", c.composer)] {
                let surface = at(surface);
                let dark = mode == Mode::Dark;
                let step = if dark {
                    surface - page
                } else {
                    (surface - page).abs()
                };
                assert!(
                    step >= OUTLINE_FREE_STEP,
                    "{mode:?} {contrast:?} {name} is {step} from the page"
                );
            }
            for (name, under) in [("page", page), ("card", at(c.card)), ("menu", at(c.popover))] {
                let step = (over(c.field, under) - under).abs();
                assert!(
                    step >= OUTLINE_FREE_STEP,
                    "{mode:?} {contrast:?} a field is {step} from the {name}"
                );
            }
            let card = at(c.card);
            assert!(over(c.field_focus, card) != over(c.field, card));
        }
    }
}

#[test]
fn outlines_off_clears_every_box_line_and_on_keeps_it() {
    for mode in [Mode::Dark, Mode::Light] {
        let off = build(mode, None, false);
        let c = off.color;
        for line in [
            c.card_line,
            c.input_line,
            c.selected_line,
            c.outline,
            c.outline_strong,
        ] {
            assert_eq!(line.a, 0.0);
        }
        assert!(off.shadow.control.is_empty());
        assert!(off.shadow.card.iter().all(|s| !s.inset));
        // Dividers are not outlines.
        assert!(c.border.a > 0.0);

        let on = build(mode, None, true);
        assert!(on.color.input_line.a > 0.0 && on.color.outline.a > 0.0);
        assert!(!on.shadow.control.is_empty());
        assert_eq!(on.color.field_focus, on.color.field);
    }
}
