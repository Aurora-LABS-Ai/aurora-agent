//! A clipped line of text is cut at its line box, so the box must hold the
//! face's ascent plus descent, or "g", "p", "q", "y" and "j" lose their tails.
//! Read from the font files themselves: the shipped ones, and Windows' own.

use std::path::{Path, PathBuf};

use aurora_theme as theme;

/// Line heights a single clipped line may be drawn with: the clip box, and the
/// window's own for text that sets none. (`LINE_UI` and tighter are for text
/// that is not clipped.)
const BOXES: &[(&str, f32)] = &[
    ("LINE_CLIP", theme::LINE_CLIP),
    ("LINE_BODY", theme::LINE_BODY),
    ("LINE_WINDOW", theme::LINE_WINDOW),
];

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([data[at], data[at + 1]])
}

fn table(data: &[u8], tag: &[u8; 4]) -> usize {
    let count = usize::from(u16_at(data, 4));
    (0..count)
        .map(|i| 12 + i * 16)
        .find(|&at| &data[at..at + 4] == tag)
        .map(|at| u32::from_be_bytes(data[at + 8..at + 12].try_into().unwrap()) as usize)
        .unwrap_or_else(|| panic!("no {} table", String::from_utf8_lossy(tag)))
}

/// Ascent plus descent as a share of the text size: the larger of the two ways a
/// font states it, so a pass holds whichever DirectWrite reads.
fn glyph_height(file: &Path) -> f32 {
    let data = std::fs::read(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let units = f32::from(u16_at(&data, table(&data, b"head") + 18));
    let hhea = table(&data, b"hhea");
    let ascender = i16::from_be_bytes([data[hhea + 4], data[hhea + 5]]);
    let descender = i16::from_be_bytes([data[hhea + 6], data[hhea + 7]]);
    let os2 = table(&data, b"OS/2");
    let windows = f32::from(u16_at(&data, os2 + 74)) + f32::from(u16_at(&data, os2 + 76));
    (f32::from(ascender) - f32::from(descender)).max(windows) / units
}

fn faces() -> Vec<PathBuf> {
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts");
    let windows = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into()));
    let mut faces = vec![
        shipped.join("inter/Inter-Regular.ttf"),
        shipped.join("inter/Inter-SemiBold.ttf"),
        shipped.join("geist/Geist-Regular.ttf"),
        shipped.join("geist/Geist-SemiBold.ttf"),
        shipped.join("geist/GeistMono-Regular.ttf"),
        shipped.join("jetbrains-mono/JetBrainsMono-Regular.ttf"),
    ];
    faces.extend(
        ["segoeui.ttf", "seguisb.ttf", "consola.ttf"]
            .map(|name| windows.join("Fonts").join(name)),
    );
    faces
}

#[test]
fn every_clipped_line_box_holds_the_letters_of_every_face() {
    let mut cut = Vec::new();
    for face in faces() {
        let tall = glyph_height(&face);
        for &(name, line) in BOXES {
            for size in [11.0_f32, 12.0, 13.0, 14.0] {
                for scale in [1.0_f32, 1.25, 1.5] {
                    // Whole device pixels, rounded down: the worst the box can be.
                    let room = (size * line * scale).floor();
                    let need = size * tall * scale;
                    if room < need.floor() {
                        cut.push(format!(
                            "{}: {name} at {size}px, {scale}x: {room} < {need:.1}",
                            face.file_name().unwrap().to_string_lossy()
                        ));
                    }
                }
            }
        }
    }
    assert!(cut.is_empty(), "\n{}\n", cut.join("\n"));
}

#[test]
fn a_box_of_the_text_size_would_cut_the_interface_face() {
    let windows = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into()));
    assert!(glyph_height(&windows.join("Fonts/segoeui.ttf")) > 1.3);
}
