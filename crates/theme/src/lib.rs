//! Aurora's theme: the ONE source of truth for colour, fonts, text sizes,
//! weights, corners, shadows and motion in the native window.
//!
//! Laid out as Codex does it, top to bottom:
//!
//! 1. **Inputs**: six values per appearance (surface, ink, accent, contrast,
//!    added, removed).
//! 2. **Engine**: [`derive_palette`], a port of
//!    `src/kernel/lib/theme/palette.ts`. A test holds it equal to the real file.
//! 3. **Roles**: [`Colors`], what a colour is FOR, mixed here and nowhere else
//!    (`src/apps/agent/theme/agent-window/01-root.css`).
//! 4. **Type**: fonts, sizes, weights, line heights.
//! 5. **Spacing and controls**: [`space`], [`icon`], [`control`], [`stroke`],
//!    [`opacity`], layout widths.
//! 6. **Shape**, 7. **Shadow**, 8. **Motion**.
//! 9. **Kit**: [`init`] and [`set_appearance`] hand all of it to gpui-kit, so its
//!    controls follow the same theme.
//!
//! Views read it with [`get`]: `let t = theme::get(cx);` then
//! `div().bg(t.color.rail).text_role(Role::Name, cx)`.

// The old size names are deprecated for the packages, not for this crate.
#![allow(deprecated)]

mod text;
pub use text::{Role, TextRole, TextSpec, TextTable};

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use gpui_kit::base::actions::Cancel;
use gpui_kit::base::{set_reduce_motion_preference, ReduceMotionPreference, Root, RootPlugin};
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::{Theme as KitTheme, ThemeMode};
use gpui_kit::{
    px, rgb, App, BoxShadow, Context, Div, Empty, FontFeatureTag, FontFeatures, FontWeight,
    Global, Hsla,
    IntoElement, Pixels, Render, Rgba, SharedString, Stateful, Styled as _,
    Window,
    WindowAppearance,
};

// ═══ 1. Inputs ═══════════════════════════════════════════════════════════════

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    Dark,
    Light,
}

impl Appearance {
    pub fn is_dark(self) -> bool {
        self == Appearance::Dark
    }

    pub fn toggled(self) -> Self {
        match self {
            Appearance::Dark => Appearance::Light,
            Appearance::Light => Appearance::Dark,
        }
    }
}

/// An opaque sRGB colour as the palette engine works on it: whole channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// `hex(0x2f90eb)`.
pub const fn hex(value: u32) -> Rgb {
    Rgb {
        r: (value >> 16) as u8,
        g: (value >> 8) as u8,
        b: value as u8,
    }
}

const BLACK: Rgb = hex(0x000000);
const WHITE: Rgb = hex(0xffffff);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaletteInputs {
    pub surface: Rgb,
    pub ink: Rgb,
    pub accent: Rgb,
    pub contrast: f64,
    pub diff_added: Rgb,
    pub diff_removed: Rgb,
}

/// Codex's stock inputs.
pub const fn codex_inputs(appearance: Appearance) -> PaletteInputs {
    match appearance {
        Appearance::Dark => PaletteInputs {
            surface: hex(0x181818),
            ink: hex(0xffffff),
            accent: hex(0x339cff),
            contrast: 60.0,
            diff_added: hex(0x40c977),
            diff_removed: hex(0xfa423e),
        },
        Appearance::Light => PaletteInputs {
            surface: hex(0xffffff),
            ink: hex(0x1a1c1f),
            accent: hex(0x339cff),
            contrast: 45.0,
            diff_added: hex(0x00a240),
            diff_removed: hex(0xba2623),
        },
    }
}

/// Aurora's shipped inputs: `#2f90eb` clears 3:1 against white and light rails.
/// The native window's dark base is `#111111`, darker than Codex's `#181818`
/// (Alvan's choice, 2026-12-23).
pub const fn aurora_inputs(appearance: Appearance) -> PaletteInputs {
    let mut inputs = codex_inputs(appearance);
    inputs.accent = hex(0x2f90eb);
    if matches!(appearance, Appearance::Dark) {
        inputs.surface = hex(0x111111);
    }
    inputs
}

/// Appearance's contrast slider (0..100, 50 is stock) as the engine's input.
pub fn contrast_input(appearance: Appearance, slider: f64) -> f64 {
    let value = codex_inputs(appearance).contrast + (slider - 50.0);
    value.clamp(0.0, 100.0)
}

// ── Settings: the only way to change the look ────────────────────────────────

/// Follow Windows, or one of the two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Dark,
    Light,
    System,
}

/// One scale over every spacing and control step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    Compact,
    #[default]
    Normal,
    Roomy,
}

impl Density {
    pub fn scale(self) -> f32 {
        match self {
            Density::Compact => 0.85,
            Density::Normal => 1.0,
            Density::Roomy => 1.2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReduceMotion {
    /// What Windows says ("Animation effects").
    #[default]
    System,
    On,
    Off,
}

/// The colours of one appearance.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorChoice {
    #[serde(with = "hex_text")]
    pub background: Rgb,
    #[serde(with = "hex_text")]
    pub text: Rgb,
    #[serde(with = "hex_text")]
    pub accent: Rgb,
    /// 0 to 100, 50 is stock.
    pub contrast: f32,
}

impl ColorChoice {
    pub const fn stock(appearance: Appearance) -> Self {
        let inputs = aurora_inputs(appearance);
        Self {
            background: inputs.surface,
            text: match appearance {
                Appearance::Dark => hex(0xf0f0f0),
                Appearance::Light => inputs.ink,
            },
            accent: inputs.accent,
            contrast: 50.0,
        }
    }
}

// A half-written colour table takes the dark stock for what it lacks; the
// limits then put a light table right.
impl Default for ColorChoice {
    fn default() -> Self {
        Self::stock(Appearance::Dark)
    }
}

mod hex_text {
    use serde::{de::Error as _, Deserialize, Deserializer, Serializer};

    use super::Rgb;

    pub fn serialize<S: Serializer>(c: &Rgb, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Rgb, D::Error> {
        let text = String::deserialize(d)?;
        text.strip_prefix('#')
            .filter(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|digits| u32::from_str_radix(digits, 16).ok())
            .map(super::hex)
            .ok_or_else(|| D::Error::custom(format!("not a #rrggbb colour: {text}")))
    }
}

/// One setting, to reset on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Mode,
    DarkColors,
    LightColors,
    UiFont,
    UiSize,
    CodeFont,
    CodeSize,
    ChatSize,
    ChatLine,
    Roundness,
    Spacing,
    Motion,
    InlineCode,
    Outlines,
}

/// Everything about the look a person may change. Each value is held inside
/// limits by [`Settings::limited`], which every road into the theme goes through.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    pub dark: ColorChoice,
    pub light: ColorChoice,
    pub ui_font: String,
    pub ui_size: f32,
    pub code_font: String,
    pub code_size: f32,
    pub chat_size: f32,
    pub chat_line: f32,
    /// 0 is square, 1 is stock, 2 is twice as round.
    pub roundness: f32,
    pub spacing: Density,
    pub reduce_motion: ReduceMotion,
    /// Inline code in a box, or only in the code face.
    pub inline_code_box: bool,
    /// A line around cards, fields, buttons and tiles. Off: only their fill
    /// sets them apart. Lines that divide rows and tabs are not outlines.
    pub outlines: bool,
    /// Which stock the file was written under. An older one takes the new
    /// fonts and sizes once; see [`Settings::load`].
    #[serde(default)]
    pub version: u32,
}

/// The stock now: as [`INTER_VERSION`], with JetBrains Mono for code.
pub const SETTINGS_VERSION: u32 = 3;
/// The stock of 2026-12-24: Inter, Geist headings, one size step up. Its code
/// face was still Consolas, and every saved file names it, chosen or not.
const INTER_VERSION: u32 = 2;

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Dark,
            dark: ColorChoice::stock(Appearance::Dark),
            light: ColorChoice::stock(Appearance::Light),
            ui_font: UI_FONT.to_string(),
            ui_size: 14.0,
            code_font: CODE_FONT.to_string(),
            code_size: 13.0,
            chat_size: 15.0,
            chat_line: 1.75,
            roundness: 1.0,
            spacing: Density::Normal,
            reduce_motion: ReduceMotion::System,
            inline_code_box: false,
            outlines: false,
            version: SETTINGS_VERSION,
        }
    }
}

pub const UI_SIZE_LIMITS: (f32, f32) = (11.0, 18.0);
pub const CODE_SIZE_LIMITS: (f32, f32) = (10.0, 22.0);
pub const CHAT_SIZE_LIMITS: (f32, f32) = (12.0, 22.0);
pub const CHAT_LINE_LIMITS: (f32, f32) = (1.2, 2.0);
pub const ROUNDNESS_LIMITS: (f32, f32) = (0.0, 2.0);

/// The settings file, inside the folder the caller names.
pub const SETTINGS_FILE: &str = "native-theme.json";

/// The file as it was before the new stock, beside it. One already there is the
/// older truth and stays.
fn keep_the_old_file(folder: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let kept = folder.join(SETTINGS_FILE_BEFORE);
    match std::fs::OpenOptions::new().write(true).create_new(true).open(kept) {
        Ok(mut file) => file.write_all(text.as_bytes()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

/// Where the file from before [`SETTINGS_VERSION`] is kept.
pub const SETTINGS_FILE_BEFORE: &str = "native-theme.before-inter.json";

fn within(value: f32,(low, high): (f32, f32), stock: f32) -> f32 {
    if value.is_finite() {
        value.clamp(low, high)
    } else {
        stock
    }
}

fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Colours a window can be read in: a dark mode stays dark, a light one light,
/// and text and accent stand clear of the background.
fn readable(choice: ColorChoice, appearance: Appearance) -> ColorChoice {
    let stock = ColorChoice::stock(appearance);
    let fits = match appearance {
        Appearance::Dark => luminance(choice.background) <= 0.12,
        Appearance::Light => luminance(choice.background) >= 0.7,
    };
    let background = if fits {
        choice.background
    } else {
        stock.background
    };
    ColorChoice {
        background,
        text: if contrast_ratio(choice.text, background) >= 4.5 {
            choice.text
        } else {
            stock.text
        },
        accent: if contrast_ratio(choice.accent, background) >= 1.8 {
            choice.accent
        } else {
            stock.accent
        },
        contrast: within(choice.contrast, (0.0, 100.0), 50.0),
    }
}

fn font_name(name: &str, stock: &str) -> String {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        stock.to_string()
    } else {
        name.to_string()
    }
}

impl Settings {
    /// The same settings with every value inside its limits.
    pub fn limited(&self) -> Settings {
        let stock = Settings::default();
        Settings {
            mode: self.mode,
            dark: readable(self.dark, Appearance::Dark),
            light: readable(self.light, Appearance::Light),
            ui_font: font_name(&self.ui_font, &stock.ui_font),
            ui_size: within(self.ui_size, UI_SIZE_LIMITS, stock.ui_size),
            code_font: font_name(&self.code_font, &stock.code_font),
            code_size: within(self.code_size, CODE_SIZE_LIMITS, stock.code_size),
            chat_size: within(self.chat_size, CHAT_SIZE_LIMITS, stock.chat_size),
            chat_line: within(self.chat_line, CHAT_LINE_LIMITS, stock.chat_line),
            roundness: within(self.roundness, ROUNDNESS_LIMITS, stock.roundness),
            spacing: self.spacing,
            reduce_motion: self.reduce_motion,
            inline_code_box: self.inline_code_box,
            outlines: self.outlines,
            version: self.version,
        }
    }

    pub fn reset(&mut self, setting: Setting) {
        let stock = Settings::default();
        match setting {
            Setting::Mode => self.mode = stock.mode,
            Setting::DarkColors => self.dark = stock.dark,
            Setting::LightColors => self.light = stock.light,
            Setting::UiFont => self.ui_font = stock.ui_font,
            Setting::UiSize => self.ui_size = stock.ui_size,
            Setting::CodeFont => self.code_font = stock.code_font,
            Setting::CodeSize => self.code_size = stock.code_size,
            Setting::ChatSize => self.chat_size = stock.chat_size,
            Setting::ChatLine => self.chat_line = stock.chat_line,
            Setting::Roundness => self.roundness = stock.roundness,
            Setting::Spacing => self.spacing = stock.spacing,
            Setting::Motion => self.reduce_motion = stock.reduce_motion,
            Setting::InlineCode => self.inline_code_box = stock.inline_code_box,
            Setting::Outlines => self.outlines = stock.outlines,
        }
    }

    /// Read the file in `folder`. A missing file is the defaults; a damaged one
    /// is the defaults and a line in the log.
    pub fn load(folder: &Path) -> Settings {
        let file = folder.join(SETTINGS_FILE);
        let text = match std::fs::read_to_string(&file) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Settings::default()
            }
            Err(error) => {
                log::warn!("theme: {} could not be read: {error}", file.display());
                return Settings::default();
            }
        };
        match serde_json::from_str::<Settings>(&text) {
            Ok(settings) if settings.version >= SETTINGS_VERSION => settings.limited(),
            // Only the old code face gives way, everything set stays; the file
            // is written when the person next changes something.
            Ok(mut settings) if settings.version == INTER_VERSION => {
                if settings.code_font == FALLBACK_CODE_FONT {
                    settings.reset(Setting::CodeFont);
                }
                settings.version = SETTINGS_VERSION;
                settings.limited()
            }
            Ok(settings) => {
                let settings = settings.on_the_new_stock().limited();
                if let Err(error) = keep_the_old_file(folder, &text).and_then(|()| settings.save(folder)) {
                    log::warn!("theme: {} was not moved to the new stock: {error}", file.display());
                }
                settings
            }
            Err(error) => {
                log::warn!("theme: {} is damaged: {error}", file.display());
                Settings::default()
            }
        }
    }

    /// Fonts, sizes and line height from the stock; everything else as set.
    fn on_the_new_stock(&self) -> Settings {
        let stock = Settings::default();
        Settings {
            ui_font: stock.ui_font,
            ui_size: stock.ui_size,
            code_font: stock.code_font,
            code_size: stock.code_size,
            chat_size: stock.chat_size,
            chat_line: stock.chat_line,
            version: stock.version,
            ..self.clone()
        }
    }

    /// Write the file in `folder`, whole or not at all.
    pub fn save(&self, folder: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(folder)?;
        let text = serde_json::to_string_pretty(&self.limited())?;
        let draft = folder.join(format!("{SETTINGS_FILE}.new"));
        std::fs::write(&draft, text)?;
        std::fs::rename(draft, folder.join(SETTINGS_FILE))
    }

    fn inputs(&self, appearance: Appearance) -> PaletteInputs {
        let (choice, stock) = match appearance {
            Appearance::Dark => (self.dark, ColorChoice::stock(Appearance::Dark)),
            Appearance::Light => (self.light, ColorChoice::stock(Appearance::Light)),
        };
        let mut inputs = aurora_inputs(appearance);
        inputs.surface = choice.background;
        inputs.accent = choice.accent;
        // The stock text is the engine's own ink (and its soft white in dark).
        if choice.text != stock.text {
            inputs.ink = choice.text;
        }
        inputs.contrast = contrast_input(appearance, f64::from(choice.contrast));
        inputs
    }
}

// ═══ 2. Engine (port of palette.ts) ══════════════════════════════════════════

/// One derived value, kept exactly as `palette.ts` writes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Css {
    Hex(Rgb),
    /// Alpha in thousandths, which is what `toFixed(3)` leaves.
    Rgba(Rgb, u16),
    Transparent,
}

impl Css {
    /// The same string `palette.ts` produces.
    pub fn to_css(self) -> String {
        match self {
            Css::Hex(c) => format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b),
            Css::Rgba(c, milli) => {
                let alpha = format!("{}.{:03}", milli / 1000, milli % 1000);
                let alpha = alpha.trim_end_matches('0').trim_end_matches('.');
                format!("rgba({}, {}, {}, {alpha})", c.r, c.g, c.b)
            }
            Css::Transparent => "transparent".into(),
        }
    }

    fn tint(self) -> Tint {
        let (c, a) = match self {
            Css::Hex(c) => (c, 1.0),
            Css::Rgba(c, milli) => (c, milli as f32 / 1000.0),
            Css::Transparent => (BLACK, 0.0),
        };
        Tint {
            r: c.r as f32 / 255.0,
            g: c.g as f32 / 255.0,
            b: c.b as f32 / 255.0,
            a,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DerivedPalette {
    pub canvas: Css,
    pub rail: Css,
    pub conversation: Css,
    pub dock: Css,
    pub surface: Css,
    pub surface_elevated: Css,
    pub composer_surface: Css,
    pub overlay: Css,
    pub text: Css,
    pub text_muted: Css,
    pub text_subtle: Css,
    pub on_accent: Css,
    pub border: Css,
    pub border_strong: Css,
    pub ring: Css,
    pub accent: Css,
    pub accent_hover: Css,
    pub control_accent: Css,
    pub added: Css,
    pub added_surface: Css,
    pub removed: Css,
    pub removed_surface: Css,
    pub warning: Css,
    pub info: Css,
    pub bubble_user: Css,
    pub bubble_assistant: Css,
    pub code_surface: Css,
    pub code_border: Css,
    pub chip_surface: Css,
    pub chip_text: Css,
    pub control_muted: Css,
    pub hover: Css,
    pub scroll_thumb: Css,
    pub scroll_thumb_hover: Css,
    pub shadow_pop: String,
}

fn clamp01(n: f64) -> f64 {
    n.clamp(0.0, 1.0)
}

fn lerp(a: u8, b: u8, t: f64) -> u8 {
    // `Math.round`; the result is never negative, so `round` agrees with it.
    (a as f64 + (b as f64 - a as f64) * t).round() as u8
}

fn mix_rgb(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let k = clamp01(t);
    Rgb {
        r: lerp(a.r, b.r, k),
        g: lerp(a.g, b.g, k),
        b: lerp(a.b, b.b, k),
    }
}

/// `toFixed(3)` as thousandths. JavaScript rounds the exact binary value and
/// takes the larger number on a tie, so round half up on the exact expansion.
fn milli(alpha: f64) -> u16 {
    let exact = format!("{:.40}", clamp01(alpha));
    let (whole, fraction) = exact.split_once('.').unwrap_or((exact.as_str(), "0000"));
    let digits = fraction.as_bytes();
    let thousandths: u16 = fraction[..3].parse().unwrap_or(0);
    let whole: u16 = whole.parse().unwrap_or(0);
    whole * 1000 + thousandths + u16::from(digits[3] >= b'5')
}

fn rgba(c: Rgb, a: f64) -> Css {
    Css::Rgba(c, milli(a))
}

fn channel(v: u8) -> f64 {
    let s = v as f64 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(c: Rgb) -> f64 {
    channel(c.r) * 0.2126 + channel(c.g) * 0.7152 + channel(c.b) * 0.0722
}

fn on_accent(c: Rgb) -> Rgb {
    if c.b > c.r && c.b > c.g {
        let chroma = c.b as f64 - c.r.min(c.g) as f64;
        let hue = ((c.r as f64 - c.g as f64) / chroma + 4.0) * 60.0;
        let saturation = chroma / c.b as f64;
        if (saturation >= 0.8 && (205.0..=212.0).contains(&hue))
            || (saturation >= 0.6 && (218.0..=233.0).contains(&hue) && luminance(c) <= 0.21)
        {
            return WHITE;
        }
    }
    if luminance(c) > 0.179 {
        BLACK
    } else {
        WHITE
    }
}

fn normalize_contrast(value: f64, appearance: Appearance) -> f64 {
    let def = codex_inputs(appearance).contrast;
    let base = def / 100.0;
    let linear = value / 100.0 + ((value - def) / 60.0) * 0.7;
    if value <= def {
        linear
    } else {
        base + (linear - base) * 2.0
    }
}

pub fn derive_palette(inputs: &PaletteInputs, appearance: Appearance) -> DerivedPalette {
    let dark = appearance.is_dark();
    let stock = codex_inputs(appearance);
    let c = normalize_contrast(inputs.contrast, appearance);
    let PaletteInputs {
        surface,
        ink,
        accent,
        ..
    } = *inputs;

    // Fixed per variant.
    let warning = if dark { hex(0xff8549) } else { hex(0xe25507) };
    let scrim = if dark {
        Css::Rgba(BLACK, 502)
    } else {
        Css::Rgba(BLACK, 302)
    };
    let user_message_alpha = if dark { 0.08 } else { 0.05 };
    let stock_text = dark.then(|| hex(0xf0f0f0));

    let under_t = (if dark { 0.16 } else { 0.04 })
        + (inputs.contrast - stock.contrast) * (if dark { 0.0015 } else { 0.0012 });
    let under = if dark {
        mix_rgb(surface, BLACK, under_t)
    } else {
        mix_rgb(surface, ink, under_t)
    };
    let panel = mix_rgb(
        surface,
        if dark { ink } else { WHITE },
        (if dark { 0.03 } else { 0.18 }) + c * (if dark { 0.03 } else { 0.008 }),
    );
    let control = if dark {
        mix_rgb(surface, ink, 0.06 + c * 0.05)
    } else {
        mix_rgb(surface, WHITE, 0.09 + c * 0.04)
    };
    let accent_text = if dark {
        mix_rgb(accent, WHITE, 0.3 + c * 0.15)
    } else {
        accent
    };

    let is_stock_text = surface == stock.surface && ink == stock.ink;
    let text = match stock_text {
        Some(t) if is_stock_text => t,
        _ => ink,
    };

    let border = rgba(ink, 0.06 + c * 0.04);
    let border_strong = rgba(ink, (if dark { 0.12 } else { 0.09 }) + c * 0.06);

    DerivedPalette {
        canvas: Css::Hex(surface),
        rail: Css::Hex(surface),
        dock: Css::Hex(surface),
        conversation: Css::Hex(under),
        surface: Css::Hex(panel),
        surface_elevated: Css::Hex(control),
        composer_surface: Css::Hex(panel),
        overlay: scrim,

        text: Css::Hex(text),
        text_muted: rgba(text, 0.65),
        text_subtle: rgba(
            ink,
            (if dark { 0.42 } else { 0.45 }) + c * (if dark { 0.13 } else { 0.1 }),
        ),
        on_accent: Css::Hex(on_accent(accent)),

        border,
        border_strong,
        ring: if dark {
            rgba(accent_text, 0.7 + c * 0.1)
        } else {
            Css::Hex(accent)
        },

        accent: Css::Hex(accent),
        accent_hover: if accent == stock.accent {
            Css::Hex(hex(0x0169cc))
        } else {
            Css::Hex(mix_rgb(accent, BLACK, 0.2))
        },
        control_accent: Css::Hex(accent),

        added: Css::Hex(inputs.diff_added),
        added_surface: rgba(inputs.diff_added, if dark { 0.23 } else { 0.15 }),
        removed: Css::Hex(inputs.diff_removed),
        removed_surface: rgba(inputs.diff_removed, if dark { 0.23 } else { 0.15 }),
        warning: Css::Hex(warning),
        info: Css::Hex(accent_text),

        bubble_user: rgba(text, user_message_alpha),
        bubble_assistant: Css::Transparent,
        code_surface: Css::Hex(mix_rgb(under, if dark { ink } else { BLACK }, 0.045)),
        code_border: rgba(ink, (if dark { 0.03 } else { 0.04 }) + c * 0.02),
        chip_surface: rgba(ink, 0.04 + c * 0.02),
        chip_text: rgba(text, 0.65),
        control_muted: rgba(ink, 0.04 + c * 0.02),
        hover: rgba(ink, (if dark { 0.06 } else { 0.04 }) + c * 0.03),

        scroll_thumb: border,
        scroll_thumb_hover: border_strong,

        shadow_pop: format!(
            "0 0 0 0.5px {}, 0 8px 16px -4px rgba(0, 0, 0, 0.122)",
            border.to_css()
        ),
    }
}

// ═══ Aurora's own defaults on top of the engine ══════════════════════════════

/// [`derive_palette`], plus the two places where Aurora's dark theme differs
/// from what the engine alone gives on its `#111111` base:
///
/// - Text stays `#f0f0f0`. The engine keeps that soft white only on Codex's own
///   `#181818` and would jump to pure white here. Everything mixed from the text
///   colour follows.
/// - The chat sheet is `#0f0f0f` (the engine gives `#0e0e0e`), at the stock
///   contrast only: a moved contrast slider gets the engine's own value.
///
/// With a chosen text colour or in light, this is the engine, unchanged.
pub fn aurora_palette(inputs: &PaletteInputs, appearance: Appearance) -> DerivedPalette {
    let mut palette = derive_palette(inputs, appearance);
    let base = aurora_inputs(appearance);
    if appearance.is_dark() && inputs.ink == base.ink {
        let text = hex(0xf0f0f0);
        palette.text = Css::Hex(text);
        palette.text_muted = rgba(text, 0.65);
        palette.bubble_user = rgba(text, 0.08);
        palette.chip_text = rgba(text, 0.65);
        if inputs.surface == base.surface && inputs.contrast == base.contrast {
            palette.conversation = Css::Hex(hex(0x0f0f0f));
        }
    }
    palette
}

/// Code colours, the ones today's window draws with (Shiki's `github-dark` and
/// `github-light`), named by what they colour. The chat's code, the diff and
/// the editor all read these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyntaxColors {
    pub keyword: Rgb,
    pub string: Rgb,
    pub comment: Rgb,
    pub number: Rgb,
    pub function: Rgb,
    /// Types and constructors.
    pub type_name: Rgb,
    pub variable: Rgb,
    /// Constants, booleans, properties.
    pub constant: Rgb,
    pub operator: Rgb,
    pub tag: Rgb,
    pub attribute: Rgb,
    pub link: Rgb,
    /// Text a language cannot read. The Kit's highlighter has no name for it.
    pub invalid: Rgb,
}

pub const fn syntax_colors(appearance: Appearance) -> SyntaxColors {
    match appearance {
        Appearance::Dark => SyntaxColors {
            keyword: hex(0xff7b72),
            string: hex(0xa5d6ff),
            comment: hex(0x8b949e),
            number: hex(0x79c0ff),
            function: hex(0xd2a8ff),
            type_name: hex(0xffa657),
            variable: hex(0xe6edf3),
            constant: hex(0x79c0ff),
            operator: hex(0xff7b72),
            tag: hex(0x7ee787),
            attribute: hex(0x79c0ff),
            link: hex(0xa5d6ff),
            invalid: hex(0xf85149),
        },
        Appearance::Light => SyntaxColors {
            keyword: hex(0xcf222e),
            string: hex(0x0a3069),
            comment: hex(0x6e7781),
            number: hex(0x0550ae),
            function: hex(0x8250df),
            type_name: hex(0x953800),
            variable: hex(0x1f2328),
            constant: hex(0x0550ae),
            operator: hex(0xcf222e),
            tag: hex(0x116329),
            attribute: hex(0x0550ae),
            link: hex(0x0a3069),
            invalid: hex(0x82071e),
        },
    }
}

/// The label beside the agent's pointer on a web page. The page is not Aurora's
/// and has any colour, so this goes by the page and not by the look: dark on a
/// light page, light on a dark one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnPage {
    pub fill: Hsla,
    pub text: Hsla,
    pub quiet: Hsla,
    /// The pointer's own edge, against a page of its colour.
    pub edge: Hsla,
}

pub fn on_page(dark_page: bool) -> OnPage {
    let (fill, text) = if dark_page { (hex(0xf4f4f4), hex(0x171717)) } else { (hex(0x1c1c1c), hex(0xf4f4f4)) };
    OnPage {
        fill: color_of(fill).opacity(0.96),
        text: color_of(text),
        quiet: color_of(text).opacity(0.62),
        edge: color_of(WHITE),
    }
}

/// One of [`SyntaxColors`] as a colour to draw with.
pub fn color_of(color: Rgb) -> Hsla {
    Css::Hex(color).tint().hsla()
}

/// The same colours as the Kit's highlighter reads them.
fn highlight_theme(appearance: Appearance) -> Option<HighlightTheme> {
    let c = syntax_colors(appearance);
    let color = |rgb: Rgb| serde_json::json!({ "color": Css::Hex(rgb).to_css() });
    let mode = if appearance.is_dark() { "dark" } else { "light" };
    serde_json::from_value(serde_json::json!({
        "name": "aurora",
        "appearance": mode,
        "style": { "syntax": {
            "keyword": color(c.keyword),
            "string": color(c.string),
            "string_escape": color(c.constant),
            "string_regex": color(c.string),
            "string_special": color(c.string),
            "comment": color(c.comment),
            "comment_doc": color(c.comment),
            "preproc": color(c.keyword),
            "number": color(c.number),
            "boolean": color(c.constant),
            "constant": color(c.constant),
            "property": color(c.constant),
            "function": color(c.function),
            "type": color(c.type_name),
            "constructor": color(c.type_name),
            "enum": color(c.type_name),
            "variant": color(c.type_name),
            "variable": color(c.variable),
            "variable.special": color(c.constant),
            "operator": color(c.operator),
            "tag": color(c.tag),
            "attribute": color(c.attribute),
            "link_uri": color(c.link),
            "link_text": color(c.link),
        }}
    }))
    .map_err(|error| log::warn!("theme: code colours: {error}"))
    .ok()
}

// ═══ 3. Roles ════════════════════════════════════════════════════════════════

/// A colour with alpha, unrounded, as the browser holds it while mixing.
#[derive(Clone, Copy)]
struct Tint {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

impl Tint {
    const CLEAR: Tint = Tint {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    /// CSS `color-mix(in srgb, self share, other)`: channels mix premultiplied.
    fn mix(self, share: f32, other: Tint) -> Tint {
        let rest = 1.0 - share;
        let a = self.a * share + other.a * rest;
        if a <= 0.0 {
            return Tint::CLEAR;
        }
        let ch = |x: f32, y: f32| (x * self.a * share + y * other.a * rest) / a;
        Tint {
            r: ch(self.r, other.r),
            g: ch(self.g, other.g),
            b: ch(self.b, other.b),
            a,
        }
    }

    /// `color-mix(in srgb, self share, transparent)`.
    fn alpha(self, share: f32) -> Tint {
        self.mix(share, Tint::CLEAR)
    }

    fn hsla(self) -> Hsla {
        Rgba {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
        .into()
    }
}

/// What each colour is for. Every view reads these and mixes nothing itself.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    // Frame and sheets, lowest first.
    pub canvas: Hsla,
    pub conversation: Hsla,
    pub rail: Hsla,
    pub dock: Hsla,
    pub icon_rail: Hsla,
    pub surface: Hsla,
    pub surface_elevated: Hsla,
    pub popover: Hsla,
    pub popover_hover: Hsla,
    pub overlay: Hsla,
    pub composer: Hsla,
    pub composer_band: Hsla,
    // Cards (today's V2 look, the only one here).
    pub card: Hsla,
    pub card_line: Hsla,
    /// Inline code drawn without a box: a step away from the text.
    pub inline_code_text: Hsla,
    /// A reasoning level's word, Low to Max: the accent mixed step by step into
    /// the muted text (Low, 1, 2, 3, then Max).
    pub effort: [Hsla; 5],
    // Text.
    pub text: Hsla,
    /// A row of a list that is not the chosen one (chats, settings pages,
    /// plugins, providers, files): one step under `text`, [`Role::Name`]
    /// weight. The chosen row is `text`.
    pub text_row: Hsla,
    pub text_muted: Hsla,
    pub text_subtle: Hsla,
    pub on_accent: Hsla,
    // Lines.
    pub border: Hsla,
    pub border_subtle: Hsla,
    pub border_strong: Hsla,
    /// The line around a box (a tile, a tick box, the message box): clear
    /// with outlines off.
    pub outline: Hsla,
    pub outline_strong: Hsla,
    pub input_line: Hsla,
    pub selected_line: Hsla,
    /// Keyboard focus only.
    pub focus: Hsla,
    // Rows and controls.
    pub hover: Hsla,
    /// A row's hover stepped back while the pointer is on a control inside it.
    pub hover_behind: Hsla,
    pub selected: Hsla,
    /// The selected fill made opaque over the rail.
    pub selected_on_rail: Hsla,
    pub press: Hsla,
    pub quiet: Hsla,
    pub field: Hsla,
    pub field_hover: Hsla,
    pub field_on: Hsla,
    /// A text field with the caret in it: one step in fill with outlines off.
    pub field_focus: Hsla,
    pub solid: Hsla,
    pub on_solid: Hsla,
    // Accent.
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_press: Hsla,
    pub accent_soft: Hsla,
    pub accent_soft_hover: Hsla,
    pub accent_line: Hsla,
    pub link: Hsla,
    pub info: Hsla,
    /// Selected text's background.
    pub selection: Hsla,
    // Status.
    pub added: Hsla,
    pub added_quiet: Hsla,
    pub added_surface: Hsla,
    pub added_soft: Hsla,
    pub added_line: Hsla,
    pub removed: Hsla,
    pub removed_surface: Hsla,
    pub removed_soft: Hsla,
    pub removed_line: Hsla,
    pub warning: Hsla,
    pub warning_soft: Hsla,
    pub warning_line: Hsla,
    pub warning_wash: Hsla,
    pub on_warning: Hsla,
    pub danger: Hsla,
    pub danger_press: Hsla,
    pub on_danger: Hsla,
    // Messages and code.
    pub bubble_user: Hsla,
    pub bubble_assistant: Hsla,
    pub code_surface: Hsla,
    pub code_border: Hsla,
    pub inline_code: Hsla,
    pub chip_surface: Hsla,
    pub chip_text: Hsla,
    // Loading, scrolling, floating.
    pub skeleton: Hsla,
    pub skeleton_shine: Hsla,
    pub scroll_thumb: Hsla,
    pub scroll_thumb_hover: Hsla,
    pub tooltip_bg: Hsla,
    pub tooltip_text: Hsla,
    pub tooltip_line: Hsla,
    pub transparent: Hsla,
}

/// With no line around it a box is told from the page by its fill alone. This is
/// the least a fill may differ, in steps of 255.
pub const OUTLINE_FREE_STEP: f32 = 8.0;

/// `surface`, or where it is too close to the page to be seen without a line,
/// the page moved a clear step towards the text. In light mode a darker box is
/// as good as a lighter one; in dark mode a box is always lighter.
fn stepped(surface: Tint, page: Tint, text: Tint, dark: bool) -> Tint {
    let value = |t: Tint| (t.r + t.g + t.b) / 3.0 * 255.0;
    let apart = value(surface) - value(page);
    if apart >= OUTLINE_FREE_STEP || (!dark && -apart >= OUTLINE_FREE_STEP) {
        return surface;
    }
    let reach = (value(text) - value(page)).abs().max(1.0);
    text.mix((OUTLINE_FREE_STEP + 1.0) / reach, page)
}

fn roles(p: &DerivedPalette, appearance: Appearance, outlines: bool) -> Colors {
    let dark = appearance.is_dark();
    let text = p.text.tint();
    let text_muted = p.text_muted.tint();
    let hover = p.hover.tint();
    let accent = p.accent.tint();
    let added = p.added.tint();
    let removed = p.removed.tint();
    let warning = p.warning.tint();
    let rail = p.rail.tint();
    let conversation = p.conversation.tint();
    let popover = p.surface_elevated.tint();
    let composer = p.composer_surface.tint();
    let black = Css::Hex(BLACK).tint();
    let white = Css::Hex(WHITE).tint();
    let selected = hover.mix(0.92, text);
    let apart = |surface: Tint| {
        if outlines {
            surface
        } else {
            stepped(surface, conversation, text, dark)
        }
    };
    let card = apart(p.surface.tint().mix(0.55, p.canvas.tint()));
    let line = |drawn: Tint| if outlines { drawn } else { Tint::CLEAR }.hsla();

    Colors {
        canvas: p.canvas.tint().hsla(),
        conversation: conversation.hsla(),
        rail: rail.hsla(),
        dock: p.dock.tint().hsla(),
        icon_rail: rail.hsla(),
        surface: p.surface.tint().hsla(),
        surface_elevated: popover.hsla(),
        popover: popover.hsla(),
        popover_hover: popover.mix(0.88, text).hsla(),
        overlay: p.overlay.tint().hsla(),
        composer: apart(composer).hsla(),
        card: card.hsla(),
        card_line: line(p.border.tint().alpha(0.62)),
        inline_code_text: text.mix(0.8, p.info.tint()).hsla(),
        effort: [0.35, 0.55, 0.72, 0.87, 1.0].map(|share| accent.mix(share, text_muted).hsla()),
        composer_band: if dark {
            composer.mix(0.78, black).hsla()
        } else {
            composer.mix(0.95, text).hsla()
        },

        text: text.hsla(),
        text_row: text.hsla().opacity(opacity::SOFT),
        text_muted: text_muted.hsla(),
        text_subtle: p.text_subtle.tint().hsla(),
        on_accent: p.on_accent.tint().hsla(),

        border: p.border.tint().hsla(),
        border_subtle: text.alpha(0.042).hsla(),
        border_strong: p.border_strong.tint().hsla(),
        outline: line(p.border.tint()),
        outline_strong: line(p.border_strong.tint()),
        input_line: line(p.border_strong.tint()),
        selected_line: line(text.alpha(0.07)),
        focus: p.ring.tint().hsla(),

        hover: hover.hsla(),
        hover_behind: hover.alpha(0.4).hsla(),
        selected: selected.hsla(),
        selected_on_rail: text.mix(0.15, rail).hsla(),
        press: text.alpha(0.16).hsla(),
        quiet: p.control_muted.tint().hsla(),
        field: text.alpha(0.065).hsla(),
        field_hover: text.alpha(0.11).hsla(),
        field_on: text.alpha(0.15).hsla(),
        field_focus: text.alpha(if outlines { 0.065 } else { 0.11 }).hsla(),
        solid: text.hsla(),
        on_solid: popover.hsla(),

        accent: accent.hsla(),
        accent_hover: p.accent_hover.tint().hsla(),
        accent_press: accent.mix(0.82, black).hsla(),
        accent_soft: accent.alpha(0.13).hsla(),
        accent_soft_hover: accent.alpha(0.25).hsla(),
        accent_line: accent.alpha(0.40).hsla(),
        link: accent.hsla(),
        info: p.info.tint().hsla(),
        selection: accent.alpha(0.35).hsla(),

        added: added.hsla(),
        added_quiet: added.mix(0.62, text_muted).hsla(),
        added_surface: p.added_surface.tint().hsla(),
        added_soft: added.alpha(0.15).hsla(),
        added_line: added.alpha(0.40).hsla(),
        removed: removed.hsla(),
        removed_surface: p.removed_surface.tint().hsla(),
        removed_soft: removed.alpha(0.16).hsla(),
        removed_line: removed.alpha(0.40).hsla(),
        warning: warning.hsla(),
        warning_soft: warning.alpha(0.16).hsla(),
        warning_line: warning.alpha(0.40).hsla(),
        warning_wash: warning.alpha(0.08).hsla(),
        on_warning: Css::Hex(hex(0x1a1206)).tint().hsla(),
        danger: removed.hsla(),
        danger_press: removed.mix(0.82, black).hsla(),
        on_danger: white.hsla(),

        bubble_user: p.bubble_user.tint().hsla(),
        bubble_assistant: p.bubble_assistant.tint().hsla(),
        code_surface: p.code_surface.tint().hsla(),
        code_border: p.code_border.tint().hsla(),
        inline_code: p.chip_surface.tint().hsla(),
        chip_surface: p.chip_surface.tint().hsla(),
        chip_text: p.chip_text.tint().hsla(),

        skeleton: hover.hsla(),
        skeleton_shine: text.alpha(0.16).hsla(),
        // The palette's own is the border colour, too faint to be seen.
        scroll_thumb: text.alpha(0.24).hsla(),
        scroll_thumb_hover: text.alpha(0.45).hsla(),
        tooltip_bg: if dark { popover.hsla() } else { text.hsla() },
        tooltip_text: if dark {
            text.hsla()
        } else {
            conversation.hsla()
        },
        tooltip_line: if dark {
            text.alpha(0.042).hsla()
        } else {
            Tint::CLEAR.hsla()
        },
        transparent: Tint::CLEAR.hsla(),
    }
}

// ═══ 4. Type ══════════════════════════════════════════════════════════════════════════════════════════════════════════════════


/// The faces shipped with the window (SIL Open Font License, texts beside the
/// files in `theme/fonts/`). The Look page lists them first.
pub const SHIPPED_FONTS: &[&str] = &["Inter", "Geist", "Geist Mono", "JetBrains Mono"];
/// The face of titles and headings while the interface face is the stock one.
pub const HEADING_FONT: &str = "Geist";
/// What Windows always has, for when a face cannot be loaded.
pub const FALLBACK_UI_FONT: &str = "Segoe UI";
pub const FALLBACK_CODE_FONT: &str = "Consolas";

macro_rules! face {
    ($file:literal) => {
        std::borrow::Cow::Borrowed(include_bytes!(concat!("../fonts/", $file)).as_slice())
    };
}

/// The names the text system knows, after the shipped faces joined it.
struct Installed(std::collections::HashSet<String>);

impl Global for Installed {}

/// Register the shipped faces, once per app.
fn register_fonts(cx: &mut App) {
    if cx.has_global::<Installed>() {
        return;
    }
    let added = cx.text_system().add_fonts(vec![
        face!("inter/Inter-Regular.ttf"),
        face!("inter/Inter-Medium.ttf"),
        face!("inter/Inter-SemiBold.ttf"),
        face!("geist/Geist-Regular.ttf"),
        face!("geist/Geist-Medium.ttf"),
        face!("geist/Geist-SemiBold.ttf"),
        face!("geist/GeistMono-Regular.ttf"),
        face!("geist/GeistMono-Medium.ttf"),
        face!("geist/GeistMono-SemiBold.ttf"),
        face!("jetbrains-mono/JetBrainsMono-Regular.ttf"),
        face!("jetbrains-mono/JetBrainsMono-Medium.ttf"),
        face!("jetbrains-mono/JetBrainsMono-SemiBold.ttf"),
    ]);
    if let Err(error) = added {
        log::warn!("theme: the shipped fonts did not load: {error:#}");
    }
    let names = cx.text_system().all_font_names().into_iter().collect();
    cx.set_global(Installed(names));
}

/// The Kit's menus and popovers close on a press outside and on Escape, but
/// stay open when the window is left or minimized. Every window made after
/// this sends the open one its Escape then.
fn close_menus_when_left(cx: &mut App) {
    cx.observe_new(|_: &mut Root, window, cx| {
        let Some(window) = window else { return };
        cx.observe_window_activation(window, |_, window, cx| {
            let menu = window
                .context_stack()
                .iter()
                .any(|context| context.contains("PopupMenu") || context.contains("Popover"));
            if menu && !window.is_window_active() {
                window.dispatch_action(Box::new(Cancel), cx);
            }
        })
        .detach();
    })
    .detach();
}

/// A face that is not there is drawn in Windows' own instead.
fn usable_font(name: &SharedString, fallback: &str, cx: &App) -> SharedString {
    let installed = &cx.global::<Installed>().0;
    if name.as_ref() == SYSTEM_UI_FONT || installed.is_empty() || installed.contains(name.as_ref()) {
        return name.clone();
    }
    log::warn!("theme: the font {name} is not available, using {fallback}");
    fallback.to_string().into()
}
/// The name GPUI resolves to Windows' own interface font (Segoe UI on a normal
/// PC).
pub const SYSTEM_UI_FONT: &str = ".SystemUIFont";
/// The interface face, carried in the program.
pub const UI_FONT: &str = "Inter";
/// The code face, carried in the program. Its small letters are as tall as
/// Inter's; Consolas' are a tenth lower and looked a size too small beside it.
pub const CODE_FONT: &str = "JetBrains Mono";

/// A font's name as a person reads it (the Look page's list).
pub fn font_label(name: &str) -> &str {
    if name == SYSTEM_UI_FONT {
        "Windows default"
    } else {
        name
    }
}

/// The OpenType features all of the window's text is shaped with. GPUI lists
/// only `liga`, `clig` and `calt` to DirectWrite, and a listed set replaces
/// DirectWrite's own, so without this nothing is kerned.
pub fn font_features() -> FontFeatures {
    FontFeatures::new([(FontFeatureTag::expect_valid(*b"kern"), 1)])
}

/// Puts [`font_features`] on every window's root, which all of its text
/// inherits: replies, fields, menus and the editor. A tooltip is drawn outside
/// the root and takes them itself.
struct RootText;

/// The window's rem for one pixel of [`Role::Name`]. The Kit draws its ordinary
/// text at 0.875 rem and its small text at 0.75 rem: at 8/7 those are `Name`
/// (14) and `Quiet` (12); without it a menu, a list or a field drew at 12
/// whatever we named. The two Kit steps are fixed shares of one rem, so only
/// `Name` moves them.
pub const KIT_REM: f32 = 8.0 / 7.0;

impl Render for RootText {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl RootPlugin for RootText {
    fn style(&self, surface: &mut Stateful<Div>, _: &mut Window, cx: &mut App) {
        surface.style().text.font_features = Some(font_features());
        // Text nothing names a size for. The window's rem is larger (see
        // `KIT_REM`), so it is set here.
        let body = cx.global::<Theme>().roles.get(Role::Name).size;
        surface.style().text.font_size = Some(body.into());
    }
}

/// 700 bold for the wordmark and terminal bold attribute. All other text
/// weights come from [`Role`] in [`TextTable`].
pub const WEIGHT_BOLD: FontWeight = FontWeight(700.0);

/// Line heights, as multiples of the text size.
/// The line box of one clipped line (a truncated name, a button label). A face
/// needs its ascent plus descent: Segoe UI 1.33, Geist 1.35, Geist Mono 1.48.
pub const LINE_CLIP: f32 = 1.5;
pub const LINE_TIGHT: f32 = 1.25;
pub const LINE_SNUG: f32 = 1.375;
pub const LINE_UI: f32 = 1.4;
pub const LINE_BODY: f32 = 1.5;
/// The window default.
pub const LINE_WINDOW: f32 = 1.55;
/// Headings inside a reply.
pub const LINE_HEADING: f32 = 1.3;
/// Tables inside a reply.
pub const LINE_TABLE: f32 = 1.45;

/// Heading sizes inside a reply, as multiples of the message text size.
pub const HEADING_SCALE: [f32; 4] = [1.2, 1.1, 1.0, 1.0];

/// Text sizes in use. The chrome sizes follow the interface size; the message
/// and code sizes follow the chat and code settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fonts {
    pub(crate) micro: Pixels,
    pub(crate) label: Pixels,
    pub(crate) ui: Pixels,
    pub(crate) md: Pixels,
    pub(crate) body: Pixels,
    /// A settings group's title.
    pub(crate) title: Pixels,
    /// The app's or a page's name in a side bar.
    pub(crate) app_name: Pixels,
    /// A large panel's section title, a dialog's title.
    pub(crate) panel_title: Pixels,
    pub(crate) page_title: Pixels,
    pub(crate) thought: Pixels,
    pub(crate) message: Pixels,
    pub(crate) message_user: Pixels,
    pub(crate) message_code: Pixels,
    pub message_line: f32,
    pub message_user_line: f32,
    pub message_weight: FontWeight,
}

impl Fonts {
    /// The old names, for the parts that do not name a role yet. They hold no
    /// number of their own: every size is read from the one table of roles.
    fn of(table: &TextTable) -> Self {
        let size = |role| table.get(role).size;
        Self {
            micro: size(Role::Label),
            label: size(Role::Quiet),
            ui: size(Role::Name),
            md: size(Role::Name),
            body: size(Role::Name),
            title: size(Role::Group),
            app_name: size(Role::AppName),
            panel_title: size(Role::Section),
            page_title: size(Role::Page),
            thought: size(Role::Thought),
            message: size(Role::Reply),
            message_user: size(Role::Own),
            message_code: size(Role::Code),
            message_line: table.get(Role::Reply).line,
            message_user_line: table.get(Role::Own).line,
            message_weight: table.get(Role::Reply).weight,
        }
    }
}

// ═══ 5. Spacing and controls ═════════════════════════════════════════════════

/// Every gap, padding and margin: a 4px base and three half steps, scaled by
/// the spacing setting. A size that is not here snaps to the nearest one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    /// 2px at normal spacing.
    pub half: Pixels,
    /// 4px.
    pub s1: Pixels,
    /// 6px.
    pub s1h: Pixels,
    /// 8px.
    pub s2: Pixels,
    /// 10px.
    pub s2h: Pixels,
    /// 12px.
    pub s3: Pixels,
    /// 16px.
    pub s4: Pixels,
    /// 20px.
    pub s5: Pixels,
    /// 24px.
    pub s6: Pixels,
}

fn scaled_px(size: f32, scale: f32) -> Pixels {
    px((size * scale).round())
}

impl Space {
    fn new(scale: f32) -> Self {
        let at = |size| scaled_px(size, scale);
        Self {
            half: at(2.0),
            s1: at(4.0),
            s1h: at(6.0),
            s2: at(8.0),
            s2h: at(10.0),
            s3: at(12.0),
            s4: at(16.0),
            s5: at(20.0),
            s6: at(24.0),
        }
    }
}

/// Icon sizes.
pub mod icon {
    use gpui_kit::{px, Pixels};

    pub const SM: Pixels = px(12.0);
    pub const MD: Pixels = px(14.0);
    pub const LG: Pixels = px(16.0);
    pub const XL: Pixels = px(20.0);
}

/// Height, side padding, icon and corner go together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlSize {
    pub height: Pixels,
    pub pad: Pixels,
    pub icon: Pixels,
    pub radius: Pixels,
}

/// One size ladder for buttons, inputs, menu rows and list rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Controls {
    /// 20 at normal spacing: a chip or a badge inside a row.
    pub xs: ControlSize,
    /// 28: a button inside a header or under a message.
    pub sm: ControlSize,
    /// 36: the ordinary button, field and row.
    pub md: ControlSize,
    /// 36: the round send button and the message box's round buttons.
    pub lg: ControlSize,
    /// 40: a main action, an icon-rail cell.
    pub xl: ControlSize,
}

impl Controls {
    fn new(scale: f32, space: Space, radius: Radius) -> Self {
        let size = |height, pad, icon, radius| ControlSize {
            height: scaled_px(height, scale),
            pad,
            icon,
            radius,
        };
        Self {
            xs: size(20.0, space.s1h, icon::SM, radius.sm),
            sm: size(28.0, space.s2h, icon::LG, radius.sm),
            md: size(36.0, space.s3, icon::LG, radius.md),
            lg: size(36.0, space.s3, icon::LG, radius.md),
            xl: size(40.0, space.s3, icon::XL, radius.md),
        }
    }
}

/// Line thickness.
pub mod stroke {
    use gpui_kit::{px, Pixels};

    /// Borders and rules.
    pub const HAIRLINE: Pixels = px(1.0);
    /// A quote's bar, a focus edge.
    pub const THICK: Pixels = px(2.0);
    /// The context ring's line.
    pub const RING: Pixels = px(1.8);
    /// A drawn glyph's line, on its 24-unit box.
    pub const GLYPH: f32 = 2.6;
}

/// How see-through a thing is. Fully hidden and fully shown are just 0 and 1.
pub mod opacity {
    /// Actions that wait under a message until the pointer comes.
    pub const FAINT: f32 = 0.35;
    /// A window that is not in front.
    pub const DIM: f32 = 0.55;
    /// The hairline a thought's time rides on.
    pub const RULE: f32 = 0.64;
    /// The unfilled part of the context ring, in the text colour.
    pub const RING_TRACK: f32 = 0.14;
    /// A filled button under the pointer.
    pub const SOFT: f32 = 0.88;
    /// The name of a fact beside its value, in a tooltip.
    pub const LABEL: f32 = 0.6;
    /// The shade under the agent's pointer, and its press's ring: the line and
    /// what it encloses, both going to nothing as it spreads.
    pub const HAND_SHADE: f32 = 0.18;
    pub const HAND_RING: f32 = 0.8;
    pub const HAND_RING_FILL: f32 = 0.14;
    /// The light passing through the big word on the home screen, where it is
    /// brightest, in the text colour.
    pub const LIGHT: f32 = 0.78;
}

// The shared layout widths and heights. They do not scale with spacing.
pub const WINDOW_WIDTH: Pixels = px(1280.0);
pub const WINDOW_HEIGHT: Pixels = px(800.0);
pub const WINDOW_MIN_WIDTH: Pixels = px(760.0);
pub const WINDOW_MIN_HEIGHT: Pixels = px(480.0);
pub const TITLEBAR_HEIGHT: Pixels = px(32.0);
pub const CAPTION_BUTTON_WIDTH: Pixels = px(46.0);
pub const ICON_RAIL_WIDTH: Pixels = px(48.0);
/// The chat list takes this share of the window, between the two widths.
pub const RAIL_SHARE: f32 = 0.18;
pub const RAIL_MIN_WIDTH: Pixels = px(200.0);
pub const RAIL_MAX_WIDTH: Pixels = px(320.0);
/// The side panel's share of the window.
pub const DOCK_SHARE: f32 = 0.36;
/// The narrowest and widest it can be dragged, and its share when expanded.
pub const DOCK_MIN_SHARE: f32 = 0.22;
pub const DOCK_MAX_SHARE: f32 = 0.85;
pub const DOCK_EXPANDED_SHARE: f32 = 0.72;
/// The widest a tab's title gets in the dock's strip.
pub const DOCK_TAB_MAX_WIDTH: Pixels = px(200.0);
/// The width small cards, menus and pickers are built from. Made for text of
/// 14 (`text.rs`): it was 200 for text of 12 and grows with it.
pub const MENU_WIDTH: Pixels = px(240.0);
/// The widest a tooltip's text gets; a longer one wraps (`.agw-tooltip`).
pub const TOOLTIP_WIDTH: Pixels = px(280.0);
/// A tooltip of facts, each with its name in a column of its own.
pub const TOOLTIP_FACTS_WIDTH: Pixels = px(400.0);
pub const TOOLTIP_LABEL_WIDTH: Pixels = px(76.0);
/// The transcript and composer column.
pub const COLUMN_WIDTH: Pixels = px(768.0);
/// The Images and Library pages: heading, tabs, days and pictures share it.
pub const WALL_WIDTH: Pixels = px(1080.0);
/// Settings → Profile: a board of figures and charts, wider than a column of rows.
pub const BOARD_WIDTH: Pixels = px(1320.0);
/// The narrowest a figure's tile and one of the board's panels get; below it
/// they go onto the next line.
pub const TILE_MIN_WIDTH: Pixels = px(184.0);
pub const PANEL_MIN_WIDTH: Pixels = px(300.0);
/// The small trend line in a tile, and the board's main chart.
pub const SPARK_HEIGHT: Pixels = px(40.0);
pub const CHART_HEIGHT: Pixels = px(248.0);
/// The Images page's message box (`.agw-imgbox`).
pub const IMAGE_BOX_WIDTH: Pixels = px(760.0);
/// The picture waiting to be edited in that box.
pub const BOX_PICTURE: Pixels = px(56.0);
/// Its remove button, and how far that sits past the corner.
pub const BOX_REMOVE: Pixels = px(20.0);
pub const BOX_REMOVE_OUT: Pixels = px(6.0);
/// The tallest the approval bar gets: what it glides open to and shut from.
pub const APPROVAL_HEIGHT: Pixels = px(128.0);
/// The home screen's ghost "aurora" word: its size is this share of the pane's
/// width, never more than the largest (`.agw-home-wordmark`, `min(248px, 31cqi)`).
pub const WORDMARK_MAX: Pixels = px(248.0);
pub const WORDMARK_SHARE: f32 = 0.31;
/// The same word on Settings → About.
pub const WORDMARK_ABOUT: Pixels = px(132.0);
/// The small window that stays on top (`mini`), how far it first stands from the
/// corner of the screen, and what a reply in it scrolls past.
pub const MINI_WIDTH: Pixels = px(340.0);
pub const MINI_MARGIN: Pixels = px(16.0);
pub const MINI_BODY_MAX_HEIGHT: Pixels = px(300.0);
/// The hairline between "Thought" and its time.
pub const RULE_LEAD: Pixels = px(28.0);
/// A popover hanging off a chip under the message box (checklist, background runs).
pub const POPOVER_WIDTH: Pixels = px(380.0);
/// An `ask_question` card is narrower than the message box it tucks behind.
pub const PROMPT_MAX_WIDTH: Pixels = px(720.0);
/// Its questions scroll past this.
pub const PROMPT_BODY_MAX_HEIGHT: Pixels = px(300.0);
/// An opened thought or tool output scrolls past this.
pub const BLOCK_MAX_HEIGHT: Pixels = px(280.0);
/// What stands over such an output (the command that printed it) scrolls past this.
pub const BLOCK_HEAD_MAX_HEIGHT: Pixels = px(140.0);
pub const SCROLLBAR_WIDTH: Pixels = px(10.0);
/// How far past the viewport a long list is laid out ahead of a scroll.
pub const LIST_OVERDRAW: Pixels = px(600.0);
/// The fade where a scrolling box cuts its rows off.
pub const EDGE_FADE: Pixels = px(28.0);
/// The shortest a scroll thumb gets.
/// The context ring with its percentage inside (`ContextRing.tsx`), and the
/// number's size (smaller for "100").
pub const RING_SIZE: Pixels = px(26.0);
pub const RING_NUMBER: Pixels = px(10.0);
pub const RING_NUMBER_WIDE: Pixels = px(8.4);
pub const THUMB_MIN: f32 = 24.0;
/// A picture sent with a message, as a tile.
pub const THUMB_SIZE: Pixels = px(76.0);
/// A long message of the person's shows this many lines until opened (today's
/// window with work cards on).
pub const CLAMP_LINES: usize = 3;

// ═══ 6. Shape ════════════════════════════════════════════════════════════════

/// Corners by role, all scaled by the one roundness setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Radius {
    pub none: Pixels,
    pub xxs: Pixels,
    pub xs: Pixels,
    /// A row inside a menu.
    pub sm: Pixels,
    /// A control or menu.
    pub md: Pixels,
    /// A card.
    pub lg: Pixels,
    /// A window.
    pub xl: Pixels,
    pub pill: Pixels,
    /// The person's message bubble.
    pub bubble: Pixels,
    /// The composer box.
    pub composer: Pixels,
}

impl Radius {
    fn new(scale: f32) -> Self {
        let at = |size| scaled_px(size, scale);
        Self {
            none: px(0.0),
            xxs: at(2.0),
            xs: at(3.0),
            sm: at(4.0),
            md: at(8.0),
            lg: at(12.0),
            xl: at(16.0),
            pill: if scale == 0.0 { px(0.0) } else { px(999.0) },
            bubble: at(14.0),
            composer: at(16.0),
        }
    }
}

// ═══ 7. Shadow ═══════════════════════════════════════════════════════════════

fn shade(rgb_value: u32, alpha: f32) -> Hsla {
    let mut color: Rgba = rgb(rgb_value);
    color.a = alpha;
    color.into()
}

fn drop_shadow(color: Hsla, y: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: gpui_kit::point(px(0.0), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

/// Shadows are neutral black in dark, cool ink in light, never theme colours.
#[derive(Clone, Debug)]
pub struct Shadows {
    pub sm: Vec<BoxShadow>,
    pub md: Vec<BoxShadow>,
    pub lg: Vec<BoxShadow>,
    /// A menu or popover: hairline plus one soft drop.
    pub pop: Vec<BoxShadow>,
    pub float: Vec<BoxShadow>,
    pub menu: Vec<BoxShadow>,
    pub dialog: Vec<BoxShadow>,
    pub thumb: Vec<BoxShadow>,
    /// A card at rest and under the pointer: a lit top edge, a contact shadow and
    /// a soft one that pools under it.
    pub card: Vec<BoxShadow>,
    pub card_hover: Vec<BoxShadow>,
    /// Buttons and fields: the contact shadow only.
    pub control: Vec<BoxShadow>,
}

fn shadows(appearance: Appearance, border: Hsla, outlines: bool) -> Shadows {
    let ink = 0x101621;
    let black = 0x000000;
    // The light catching a raised thing's top edge.
    let top_edge = |color| BoxShadow {
        color,
        offset: gpui_kit::point(px(0.0), px(1.0)),
        blur_radius: px(0.0),
        spread_radius: px(0.0),
        inset: true,
    };
    let white = 0xffffff;
    let pop = vec![
        BoxShadow {
            color: border,
            offset: gpui_kit::point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: px(0.5),
            inset: false,
        },
        drop_shadow(shade(black, 0.122), 8.0, 16.0, -4.0),
    ];
    let mut out = match appearance {
        Appearance::Dark => Shadows {
            sm: vec![drop_shadow(shade(black, 0.2), 1.0, 2.0, -1.0)],
            md: vec![drop_shadow(shade(black, 0.36), 4.0, 8.0, -2.0)],
            lg: vec![
                drop_shadow(shade(black, 0.2), 10.0, 15.0, -3.0),
                drop_shadow(shade(black, 0.2), 4.0, 6.0, -4.0),
            ],
            pop,
            float: vec![drop_shadow(shade(black, 0.28), 6.0, 18.0, 0.0)],
            menu: vec![drop_shadow(shade(black, 0.42), 12.0, 32.0, 0.0)],
            dialog: vec![drop_shadow(shade(black, 0.45), 18.0, 50.0, 0.0)],
            thumb: vec![drop_shadow(shade(black, 0.35), 1.0, 2.0, 0.0)],
            card: vec![
                top_edge(shade(white, 0.045)),
                drop_shadow(shade(black, 0.18), 1.0, 2.0, 0.0),
                drop_shadow(shade(black, 0.30), 6.0, 16.0, -10.0),
            ],
            card_hover: vec![
                top_edge(shade(white, 0.06)),
                drop_shadow(shade(black, 0.20), 2.0, 4.0, 0.0),
                drop_shadow(shade(black, 0.38), 10.0, 24.0, -10.0),
            ],
            control: vec![
                top_edge(shade(white, 0.04)),
                drop_shadow(shade(black, 0.16), 1.0, 2.0, 0.0),
            ],
        },
        Appearance::Light => Shadows {
            sm: vec![drop_shadow(shade(ink, 0.08), 1.0, 2.0, -1.0)],
            md: vec![drop_shadow(shade(ink, 0.12), 4.0, 10.0, -2.0)],
            lg: vec![
                drop_shadow(shade(ink, 0.12), 10.0, 20.0, -4.0),
                drop_shadow(shade(ink, 0.08), 4.0, 8.0, -4.0),
            ],
            pop,
            float: vec![drop_shadow(shade(ink, 0.14), 6.0, 18.0, 0.0)],
            menu: vec![drop_shadow(shade(ink, 0.16), 12.0, 28.0, 0.0)],
            dialog: vec![drop_shadow(shade(ink, 0.22), 18.0, 48.0, 0.0)],
            thumb: vec![drop_shadow(shade(ink, 0.18), 1.0, 2.0, 0.0)],
            card: vec![
                top_edge(shade(white, 0.90)),
                drop_shadow(shade(ink, 0.05), 1.0, 2.0, 0.0),
                drop_shadow(shade(ink, 0.14), 8.0, 20.0, -12.0),
            ],
            card_hover: vec![
                top_edge(shade(white, 1.0)),
                drop_shadow(shade(ink, 0.07), 2.0, 4.0, 0.0),
                drop_shadow(shade(ink, 0.20), 12.0, 26.0, -12.0),
            ],
            control: vec![
                top_edge(shade(white, 0.80)),
                drop_shadow(shade(ink, 0.06), 1.0, 2.0, 0.0),
            ],
        },
    };
    if !outlines {
        // No lit edge anywhere, and buttons and fields lie flat.
        out.card.retain(|s| !s.inset);
        out.card_hover.retain(|s| !s.inset);
        out.control.clear();
    }
    out
}

// ═══ 8. Motion ═══════════════════════════════════════════════════════════════

/// Durations and curves. Ordinary menus do not animate at all.
pub mod motion {
    use std::time::Duration;

    /// Hover, press, colour.
    pub const FAST: Duration = Duration::from_millis(120);
    /// A panel opening, a chevron turning.
    pub const BASE: Duration = Duration::from_millis(160);
    /// A larger reveal.
    pub const SLOW: Duration = Duration::from_millis(240);
    /// Anything leaving.
    pub const EXIT: Duration = Duration::from_millis(100);
    /// How a dropdown or hover card opens, and its delay.
    pub const SWEEP: Duration = Duration::from_millis(320);
    pub const SWEEP_DELAY: Duration = Duration::from_millis(30);
    /// Every height that opens or folds in the transcript.
    pub const GLIDE: Duration = Duration::from_millis(280);
    /// One pass of the light over "Thinking…".
    pub const SHIMMER: Duration = Duration::from_millis(2500);
    /// A card shown for a moment on its own, then put away.
    pub const REVEAL: Duration = Duration::from_millis(3500);
    /// The header's chip that a chat has ended, long enough to be clicked.
    pub const ENDED: Duration = Duration::from_secs(5);
    /// The ring's number running to its new value: this, plus a step for each
    /// number passed, never more than the longest.
    pub const COUNT: Duration = Duration::from_millis(450);
    pub const COUNT_STEP: Duration = Duration::from_millis(60);
    pub const COUNT_MAX: Duration = Duration::from_millis(900);
    /// One run of the working dot matrix (`agw-dot-matrix`), linear and repeating.
    pub const MATRIX: Duration = Duration::from_millis(1900);
    /// The agent's pointer crossing a page: the shortest and longest sweep, and
    /// the ring its press leaves.
    pub const HAND_MIN: Duration = Duration::from_millis(260);
    pub const HAND_MAX: Duration = Duration::from_millis(620);
    pub const HAND_RING: Duration = Duration::from_millis(520);
    /// One pass of the light through the big word on the home screen, and how
    /// long from the start of one to the start of the next: mostly rest.
    pub const LIGHT: Duration = Duration::from_millis(3200);
    pub const LIGHT_EVERY: Duration = Duration::from_secs(10);
    /// Once round the message box: the light on its edge while a prompt is
    /// refined.
    pub const ROUND: Duration = Duration::from_millis(2200);

    /// A CSS `cubic-bezier(x1, y1, x2, y2)`.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Curve(pub f32, pub f32, pub f32, pub f32);

    pub const ENTER: Curve = Curve(0.16, 1.0, 0.3, 1.0);
    pub const POP: Curve = Curve(0.2, 0.9, 0.3, 1.0);
    pub const OUT: Curve = Curve(0.0, 0.0, 0.2, 1.0);
    pub const STANDARD: Curve = Curve(0.4, 0.0, 0.2, 1.0);
    pub const SPRING: Curve = Curve(0.34, 1.4, 0.6, 1.0);
    pub const SNAPPY: Curve = Curve(0.23, 1.0, 0.32, 1.0);
    pub const LEAVE: Curve = Curve(0.8, 0.0, 0.4, 1.0);

    impl Curve {
        /// The eased value at time `t` (0..1), for `with_animation`.
        pub fn at(self, t: f32) -> f32 {
            let axis = |a: f32, b: f32, s: f32| {
                let r = 1.0 - s;
                3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
            };
            let t = t.clamp(0.0, 1.0);
            let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
            for _ in 0..24 {
                let mid = (lo + hi) / 2.0;
                if axis(self.0, self.2, mid) < t {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            axis(self.1, self.3, (lo + hi) / 2.0)
        }
    }
}

// ═══ 9. The window's theme, and gpui-kit's ═════════════════════════════════════════════════════════════════════

/// A terminal's colours (`TerminalPanel.tsx`), also used for a command's output.
#[derive(Clone, Copy, Debug)]
pub struct Terminal {
    /// ANSI 0 to 15, in order.
    pub ansi: [Hsla; 16],
    /// Text, and the cursor.
    pub foreground: Hsla,
    pub cursor: Hsla,
    /// The letter under the cursor.
    pub cursor_accent: Hsla,
    pub selection: Hsla,
}

fn terminal(appearance: Appearance, sheet: Hsla) -> Terminal {
    const DARK: [u32; 16] = [
        0x000000, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xe5e5e5, 0x666666,
        0xf14c4c, 0x23d18b, 0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xe5e5e5,
    ];
    const LIGHT: [u32; 16] = [
        0x000000, 0xcd3131, 0x00bc00, 0x949800, 0x0451a5, 0xbc05bc, 0x0598bc, 0x555555, 0x666666,
        0xcd3131, 0x14ce14, 0xb5ba00, 0x0451a5, 0xbc05bc, 0x0598bc, 0xa5a5a5,
    ];
    let (table, text, selection) = match appearance {
        Appearance::Dark => (DARK, 0xcccccc, 0x264f78),
        Appearance::Light => (LIGHT, 0x333333, 0xadd6ff),
    };
    Terminal {
        ansi: table.map(|value| rgb(value).into()),
        foreground: rgb(text).into(),
        cursor: rgb(text).into(),
        cursor_accent: sheet,
        selection: rgb(selection).into(),
    }
}

/// What Windows asks for, used when a setting follows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Windows {
    pub appearance: Appearance,
    /// "Animation effects" is switched off.
    pub reduce_motion: bool,
}

fn display_cut(name: &str) -> String {
    match name.strip_suffix(" Text") {
        Some(family) => format!("{family} Display"),
        None => name.to_string(),
    }
}

/// Everything a view reads. Kept as a global; read it with [`get`] on every
/// draw, so a changed setting shows at once.
#[derive(Clone, Debug)]
pub struct Theme {
    pub appearance: Appearance,
    /// The engine's inputs for this appearance.
    pub inputs: PaletteInputs,
    pub color: Colors,
    pub font: Fonts,
    /// The one table of text roles; read with [`TextRole::text_role`].
    pub roles: TextTable,
    pub space: Space,
    pub control: Controls,
    pub radius: Radius,
    pub shadow: Shadows,
    pub ui_font: SharedString,
    /// The cut for large headings: "… Text" faces have a "… Display" one.
    pub display_font: SharedString,
    pub code_font: SharedString,
    pub reduce_motion: bool,
    pub terminal: Terminal,
    pub settings: Settings,
}

impl Global for Theme {}

impl Theme {
    /// Build a theme without touching the app.
    pub fn build(settings: &Settings, windows: Windows) -> Self {
        let settings = settings.limited();
        let appearance = match settings.mode {
            Mode::Dark => Appearance::Dark,
            Mode::Light => Appearance::Light,
            Mode::System => windows.appearance,
        };
        let inputs = settings.inputs(appearance);
        let palette = aurora_palette(&inputs, appearance);
        let color = roles(&palette, appearance, settings.outlines);
        let scale = settings.spacing.scale();
        let space = Space::new(scale);
        let radius = Radius::new(settings.roundness);
        let roles = TextTable::new(&settings);
        Self {
            appearance,
            inputs,
            color,
            font: Fonts::of(&roles),
            roles,
            space,
            control: Controls::new(scale, space, radius),
            radius,
            shadow: shadows(appearance, color.border, settings.outlines),
            ui_font: settings.ui_font.clone().into(),
            display_font: if settings.ui_font == UI_FONT {
                HEADING_FONT.into()
            } else {
                display_cut(&settings.ui_font).into()
            },
            code_font: settings.code_font.clone().into(),
            terminal: terminal(appearance, color.conversation),
            reduce_motion: match settings.reduce_motion {
                ReduceMotion::System => windows.reduce_motion,
                ReduceMotion::On => true,
                ReduceMotion::Off => false,
            },
            settings,
        }
    }
}

/// The current theme. [`init`] must have run.
pub fn get(cx: &App) -> &Theme {
    cx.global::<Theme>()
}

/// Install the stock theme. Call once, after `gpui_kit::init(cx)`.
pub fn init(cx: &mut App, appearance: Appearance) {
    let settings = Settings {
        mode: match appearance {
            Appearance::Dark => Mode::Dark,
            Appearance::Light => Mode::Light,
        },
        ..Settings::default()
    };
    apply(cx, &settings);
}

/// The one way to change the look: every open window redraws with it.
pub fn apply(cx: &mut App, settings: &Settings) {
    set_reduce_motion_preference(
        match settings.reduce_motion {
            ReduceMotion::System => ReduceMotionPreference::System,
            ReduceMotion::On => ReduceMotionPreference::Reduce,
            ReduceMotion::Off => ReduceMotionPreference::Allow,
        },
        cx,
    );
    let system = match cx.window_appearance() {
        WindowAppearance::Light | WindowAppearance::VibrantLight => Appearance::Light,
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Appearance::Dark,
    };
    let windows = Windows {
        appearance: system,
        reduce_motion: cx.reduce_motion(),
    };
    register_fonts(cx);
    Root::register_plugin::<RootText>(cx, |_, _| RootText);
    close_menus_when_left(cx);
    let mut theme = Theme::build(settings, windows);
    theme.ui_font = usable_font(&theme.ui_font, FALLBACK_UI_FONT, cx);
    theme.display_font = usable_font(&theme.display_font, FALLBACK_UI_FONT, cx);
    theme.code_font = usable_font(&theme.code_font, FALLBACK_CODE_FONT, cx);
    apply_to_kit(cx, &theme);
    cx.set_global(theme);
    cx.refresh_windows();
}

/// The dark / light switch.
pub fn set_appearance(cx: &mut App, appearance: Appearance) {
    let mut settings = get(cx).settings.clone();
    settings.mode = match appearance {
        Appearance::Dark => Mode::Dark,
        Appearance::Light => Mode::Light,
    };
    apply(cx, &settings);
}

/// Change with Windows while the mode is "follow Windows". Call once for each
/// window.
pub fn follow_window(window: &mut Window) {
    window
        .observe_window_appearance(|_, cx| {
            if get(cx).settings.mode == Mode::System {
                let settings = get(cx).settings.clone();
                apply(cx, &settings);
            }
        })
        .detach();
}

/// Hand this theme to gpui-kit, so its inputs, menus, buttons, scrollbars and
/// Markdown follow it.
fn apply_to_kit(cx: &mut App, theme: &Theme) {
    let mode = if theme.appearance.is_dark() {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    // Loads the Kit's own theme for this mode first; the edit below replaces it.
    KitTheme::change(mode, None, cx);
    let theme = theme.clone();
    KitTheme::update(cx, move |kit| {
        kit.font_family = theme.ui_font.clone();
        kit.mono_font_family = theme.code_font.clone();
        // The Kit sizes its own parts as shares of this: ordinary text 0.875
        // of it, small 0.75. It is the window's rem, not our text size.
        kit.font_size = theme.roles.get(Role::Name).size * KIT_REM;
        kit.mono_font_size = theme.roles.get(Role::Code).size;
        kit.radius = theme.radius.md;
        kit.radius_lg = theme.radius.lg;
        kit.shadow = true;
        if let Some(mut syntax) = highlight_theme(theme.appearance) {
            // A code editor is one surface: its line numbers sit on the same
            // background as the code.
            syntax.style.editor_background = Some(theme.color.conversation);
            syntax.style.editor_gutter_background = Some(theme.color.conversation);
            kit.highlight_theme = std::sync::Arc::new(syntax);
        }
        // Aurora draws no ring outside a control.
        kit.focus_ring = false;
        kit.scrollbar_mode = gpui_kit::component::scroll::ScrollbarMode::Always;
        kit.motion.duration_fast = motion::FAST;
        kit.motion.duration_normal = motion::BASE;

        let c = theme.color;
        kit.transparent = c.transparent;
        let k = &mut kit.colors;
        k.background = c.conversation;
        k.foreground = c.text;
        k.muted = c.chip_surface;
        k.muted_foreground = c.text_muted;
        k.border = c.border;
        k.window_border = c.border;
        k.popover = c.popover;
        k.popover_foreground = c.text;
        k.accent = c.hover;
        k.accent_foreground = c.text;
        k.primary = c.accent;
        k.primary_hover = c.accent_hover;
        k.primary_active = c.accent_press;
        k.primary_foreground = c.on_accent;
        k.button_primary = c.accent;
        k.button_primary_hover = c.accent_hover;
        k.button_primary_active = c.accent_press;
        k.button_primary_foreground = c.on_accent;
        k.button = c.field;
        k.button_hover = c.field_hover;
        k.button_active = c.field_on;
        k.button_foreground = c.text;
        k.secondary = c.field;
        k.secondary_hover = c.field_hover;
        k.secondary_active = c.field_on;
        k.secondary_foreground = c.text;
        k.button_secondary = c.field;
        k.button_secondary_hover = c.field_hover;
        k.button_secondary_active = c.field_on;
        k.button_secondary_foreground = c.text;
        k.danger = c.danger;
        k.danger_hover = c.danger;
        k.danger_active = c.danger_press;
        k.danger_foreground = c.on_danger;
        k.button_danger = c.danger;
        k.button_danger_hover = c.danger_press;
        k.button_danger_active = c.danger_press;
        k.button_danger_foreground = c.on_danger;
        k.success = c.added;
        k.warning = c.warning;
        k.warning_foreground = c.on_warning;
        k.info = c.info;
        k.link = c.link;
        k.link_hover = c.link;
        k.link_active = c.link;
        k.selection = c.selection;
        k.caret = c.text;
        k.input = c.input_line;
        k.ring = c.focus;
        k.list = c.transparent;
        k.list_hover = c.hover;
        k.list_active = c.selected;
        k.list_active_border = c.transparent;
        k.sidebar = c.rail;
        k.sidebar_foreground = c.text;
        k.sidebar_accent = c.selected;
        k.sidebar_accent_foreground = c.text;
        k.sidebar_border = c.border;
        k.title_bar = c.rail;
        k.title_bar_border = c.transparent;
        k.table = c.transparent;
        k.table_head = c.transparent;
        k.table_head_foreground = c.text_subtle;
        k.table_hover = c.transparent;
        k.table_row_border = c.border;
        k.scrollbar = c.transparent;
        k.scrollbar_thumb = c.scroll_thumb;
        k.scrollbar_thumb_hover = c.scroll_thumb_hover;
        k.skeleton = c.skeleton;
        k.overlay = c.overlay;
        k.switch = c.field_on;
        k.drag_border = c.accent;
        k.drop_target = c.accent_soft;
    });
}

/// A duration as the user wants it: nothing under Reduce motion.
pub fn duration(cx: &App, full: Duration) -> Duration {
    if get(cx).reduce_motion {
        Duration::ZERO
    } else {
        full
    }
}
