//! Every derived colour equals what the real `palette.ts` produces. The expected
//! values come from running that file (`gen-expected.mjs`).

use aurora_theme::{
    aurora_inputs, aurora_palette, contrast_input, derive_palette, hex, Appearance, DerivedPalette,
    PaletteInputs,
};

const EXPECTED: &str = include_str!("palette-expected.tsv");

fn appearance(name: &str) -> Appearance {
    match name {
        "dark" => Appearance::Dark,
        "light" => Appearance::Light,
        other => panic!("unknown appearance {other}"),
    }
}

fn colour(text: &str) -> aurora_theme::Rgb {
    let digits = text.strip_prefix('#').expect("a #rrggbb input");
    hex(u32::from_str_radix(digits, 16).expect("hex digits"))
}

fn token(p: &DerivedPalette, name: &str) -> String {
    let value = match name {
        "canvas" => p.canvas,
        "rail" => p.rail,
        "conversation" => p.conversation,
        "dock" => p.dock,
        "surface" => p.surface,
        "surfaceElevated" => p.surface_elevated,
        "composerSurface" => p.composer_surface,
        "overlay" => p.overlay,
        "text" => p.text,
        "textMuted" => p.text_muted,
        "textSubtle" => p.text_subtle,
        "onAccent" => p.on_accent,
        "border" => p.border,
        "borderStrong" => p.border_strong,
        "ring" => p.ring,
        "accent" => p.accent,
        "accentHover" => p.accent_hover,
        "controlAccent" => p.control_accent,
        "added" => p.added,
        "addedSurface" => p.added_surface,
        "removed" => p.removed,
        "removedSurface" => p.removed_surface,
        "warning" => p.warning,
        "info" => p.info,
        "bubbleUser" => p.bubble_user,
        "bubbleAssistant" => p.bubble_assistant,
        "codeSurface" => p.code_surface,
        "codeBorder" => p.code_border,
        "chipSurface" => p.chip_surface,
        "chipText" => p.chip_text,
        "controlMuted" => p.control_muted,
        "hover" => p.hover,
        "scrollThumb" => p.scroll_thumb,
        "scrollThumbHover" => p.scroll_thumb_hover,
        "shadowPop" => return p.shadow_pop.clone(),
        other => panic!("palette.ts has a token this port lacks: {other}"),
    };
    value.to_css()
}

#[test]
fn every_derived_colour_equals_palette_ts() {
    let mut checked = 0;
    let mut wrong = Vec::new();
    for line in EXPECTED.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f[0] == "contrast-input" {
            let got = contrast_input(appearance(f[1]), f[2].parse().unwrap());
            assert_eq!(got, f[3].parse::<f64>().unwrap(), "{line}");
            continue;
        }
        let inputs = PaletteInputs {
            surface: colour(f[1]),
            ink: colour(f[2]),
            accent: colour(f[3]),
            contrast: f[4].parse().unwrap(),
            diff_added: colour(f[5]),
            diff_removed: colour(f[6]),
        };
        let mode = appearance(f[0]);
        let got = token(&derive_palette(&inputs, mode), f[7]);
        if got != f[8] {
            wrong.push(format!("{line}  -> {got}"));
        }
        checked += 1;
    }
    println!("{checked} values compared");
    assert!(checked > 2500, "only {checked} values: regenerate the file");
    assert!(
        wrong.is_empty(),
        "{} of {checked} differ, first: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(10)]
    );
}

#[test]
fn aurora_dark_defaults_are_the_chosen_ones() {
    let dark = Appearance::Dark;
    let palette = aurora_palette(&aurora_inputs(dark), dark);
    assert_eq!(palette.canvas.to_css(), "#111111");
    assert_eq!(palette.rail.to_css(), "#111111");
    assert_eq!(palette.dock.to_css(), "#111111");
    assert_eq!(palette.conversation.to_css(), "#0f0f0f");
    assert_eq!(palette.text.to_css(), "#f0f0f0");
    assert_eq!(palette.text_muted.to_css(), "rgba(240, 240, 240, 0.65)");
    assert_eq!(palette.accent.to_css(), "#2f90eb");

    // The light theme is the engine's, untouched.
    let light = Appearance::Light;
    assert_eq!(
        aurora_palette(&aurora_inputs(light), light),
        derive_palette(&aurora_inputs(light), light)
    );
}
