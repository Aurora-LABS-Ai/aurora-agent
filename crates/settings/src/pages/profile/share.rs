//! "Copy as image" (today's `share-card.ts`): a 1200×640 picture of the
//! headline figures and the last 30 days, in the theme's colours. It is drawn
//! as SVG with the window's own faces and turned into a PNG, so it never
//! depends on what is on screen.

use std::sync::Arc;

use gpui_kit::{Hsla, Rgba};
use resvg::{tiny_skia, usvg};

use super::data::{tokens, Bar};

const WIDTH: u32 = 1200;
const HEIGHT: u32 = 640;
/// Where the bars stand, and how tall the tallest is.
const FLOOR: f32 = 540.0;
const TALLEST: f32 = 220.0;
const LEFT: f32 = 56.0;
const ACROSS: f32 = 1088.0;
/// A name longer than this is cut, so it stays on the card.
const NAME_LENGTH: usize = 48;
// The card is an exported picture with its own two shipped faces, whatever the
// window's font is set to.
const TITLES: &str = "Geist"; // theme-exempt: the exported picture
const WORDS: &str = "Inter"; // theme-exempt: the exported picture

#[derive(Clone, Copy)]
pub(super) struct Colours {
    pub ground: Hsla,
    pub text: Hsla,
    pub quiet: Hsla,
    pub accent: Hsla,
    pub line: Hsla,
}

pub(super) struct Card {
    pub name: String,
    pub date: String,
    /// `(value, label)`, four of them.
    pub facts: Vec<(String, String)>,
    pub bars: Vec<Bar>,
}

/// `fill="#rrggbb" fill-opacity="a"` for a theme colour.
fn paint(what: &str, color: Hsla, strength: f32) -> String {
    let c = Rgba::from(color);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        r##"{what}="#{:02x}{:02x}{:02x}" {what}-opacity="{:.3}""##,
        byte(c.r),
        byte(c.g),
        byte(c.b),
        c.a * strength
    )
}

fn escape(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            c => c.to_string(),
        })
        .collect()
}

fn cut(name: &str) -> String {
    if name.chars().count() <= NAME_LENGTH {
        return name.to_string();
    }
    let kept: String = name.chars().take(NAME_LENGTH - 1).collect();
    format!("{}…", kept.trim_end())
}

fn words(x: f32, y: f32, size: u32, weight: u32, face: &str, color: Hsla, text: &str) -> String {
    format!(
        r##"<text x="{x}" y="{y}" font-family="{face}" font-size="{size}" font-weight="{weight}" {}>{}</text>"##,
        paint("fill", color, 1.0),
        escape(text)
    )
}

fn bar(x: f32, y: f32, width: f32, height: f32, color: Hsla, strength: f32) -> String {
    format!(
        r##"<rect x="{x:.2}" y="{y:.2}" width="{width:.2}" height="{height:.2}" {}/>"##,
        paint("fill", color, strength)
    )
}

pub(super) fn svg(card: &Card, colours: Colours) -> String {
    let c = colours;
    let mut out = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}"><rect width="{WIDTH}" height="{HEIGHT}" {}/><rect x="1" y="1" width="{}" height="{}" fill="none" {} stroke-width="2"/>"##,
        paint("fill", c.ground, 1.0),
        WIDTH - 2,
        HEIGHT - 2,
        paint("stroke", c.line, 1.0),
    );
    out += &words(LEFT, 84.0, 34, 600, TITLES, c.text, &cut(&card.name));
    out += &words(LEFT, 116.0, 18, 400, WORDS, c.quiet, &card.date);
    for (at, (value, label)) in card.facts.iter().take(4).enumerate() {
        let x = LEFT + at as f32 * 280.0;
        out += &words(x, 210.0, 44, 600, TITLES, c.text, value);
        out += &words(x, 242.0, 15, 400, WORDS, c.quiet, label);
    }

    let most = card.bars.iter().map(Bar::tokens).max().unwrap_or(0).max(1) as f32;
    let slot = ACROSS / card.bars.len().max(1) as f32;
    let gap = (slot * 0.25).min(6.0);
    for (at, day) in card.bars.iter().enumerate() {
        let x = LEFT + at as f32 * slot + gap / 2.0;
        let width = slot - gap;
        if day.tokens() == 0 {
            out += &bar(x, FLOOR - 1.0, width, 1.0, c.accent, 0.25);
            continue;
        }
        let height = (day.tokens() as f32 / most * TALLEST).max(3.0);
        // Output on top of input, as the page's chart.
        let output = height * day.output as f32 / day.tokens() as f32;
        out += &bar(x, FLOOR - height + output, width, height - output, c.accent, 0.85);
        if output > 0.0 {
            out += &bar(x, FLOOR - height, width, output, c.accent, 0.45);
        }
    }

    let total: u64 = card.bars.iter().map(Bar::tokens).sum();
    out += &words(
        LEFT,
        596.0,
        15,
        400,
        WORDS,
        c.quiet,
        &format!(
            "{} tokens in the last 30 days, input below and output above · generated on this computer",
            tokens(total)
        ),
    );
    out += &format!(
        r##"<text x="{}" y="596" text-anchor="end" font-family="{TITLES}" font-size="21" font-weight="600" {}>Aurora Agent</text></svg>"##,
        WIDTH as f32 - LEFT,
        paint("fill", c.text, 0.92)
    );
    out
}

/// The picture as a PNG file's bytes.
pub(super) fn png(svg: &str) -> Result<Vec<u8>, String> {
    let mut options = usvg::Options::default();
    let mut faces = usvg::fontdb::Database::new();
    for face in [
        &include_bytes!("../../../../theme/fonts/inter/Inter-Regular.ttf")[..],
        &include_bytes!("../../../../theme/fonts/geist/Geist-Regular.ttf")[..],
        &include_bytes!("../../../../theme/fonts/geist/Geist-SemiBold.ttf")[..],
    ] {
        faces.load_font_data(face.to_vec());
    }
    options.fontdb = Arc::new(faces);
    let tree = usvg::Tree::from_str(svg, &options)
        .map_err(|error| format!("the picture could not be read: {error}"))?;
    let mut picture = tiny_skia::Pixmap::new(WIDTH, HEIGHT)
        .ok_or("there was no memory for the picture")?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut picture.as_mut());
    picture
        .encode_png()
        .map_err(|error| format!("the picture could not be written: {error}"))
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use gpui_kit::{rgb, Hsla};

    use super::*;

    fn colours() -> Colours {
        let ink = |value| Hsla::from(rgb(value)); // theme-exempt: test data
        Colours {
            ground: ink(0x101010), // theme-exempt: test data
            text: ink(0xf0f0f0), // theme-exempt: test data
            quiet: ink(0x808080), // theme-exempt: test data
            accent: ink(0x2f90eb), // theme-exempt: test data
            line: ink(0x2a2a2a), // theme-exempt: test data
        }
    }

    fn card(name: &str) -> Card {
        let date = NaiveDate::from_ymd_opt(2026, 12, 20).expect("day");
        let day = |input, output| Bar { date, input, output, cache: 0, requests: 1 };
        Card {
            name: name.into(),
            date: "Dec 20, 2026".into(),
            facts: vec![("12.3M".into(), "billed tokens".into())],
            bars: vec![day(900, 100), day(0, 0)],
        }
    }

    /// Pixels of one colour in the finished picture.
    fn painted(png: &[u8], want: (u8, u8, u8)) -> usize {
        let picture = tiny_skia::Pixmap::decode_png(png).expect("a png");
        assert_eq!((picture.width(), picture.height()), (WIDTH, HEIGHT));
        picture
            .pixels()
            .iter()
            .filter(|p| (p.red(), p.green(), p.blue()) == want)
            .count()
    }

    #[test]
    fn the_card_is_a_picture_with_its_words_and_bars() {
        let png = png(&svg(&card("Made Up"), colours())).expect("drawn");
        // Letters in the text colour: the faces loaded.
        assert!(painted(&png, (0xf0, 0xf0, 0xf0)) > 200);
        // The ground, and a bar that is not the ground.
        assert!(painted(&png, (0x10, 0x10, 0x10)) > 100_000);
        let without = super::png(&svg(&Card { bars: Vec::new(), ..card("Made Up") }, colours()))
            .expect("drawn");
        assert!(painted(&png, (0x10, 0x10, 0x10)) < painted(&without, (0x10, 0x10, 0x10)));
    }

    #[test]
    fn a_name_cannot_break_the_picture() {
        let long = format!("<svg>&\"{}", "x".repeat(200));
        let drawn = svg(&card(&long), colours());
        assert!(drawn.contains("&lt;svg&gt;&amp;&quot;") && drawn.contains('…'));
        assert!(png(&drawn).is_ok());
    }
}
