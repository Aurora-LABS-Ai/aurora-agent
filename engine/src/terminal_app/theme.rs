//! Colours for the terminal app: five built-in themes and the user's own.
//!
//! The five are the palettes of `Documents/aurora-terminal-palette-designs.html`
//! (Alvan picked 02, "aurora", as the default, 2026-12-09). Every theme paints
//! its own background, so the wordmark's colours are worked out against a
//! known colour rather than whatever the terminal happens to use.
//!
//! The user's file is `~/.aurora/terminal.yaml`, beside `mcp.json`:
//!
//! ```yaml
//! theme: aurora          # which theme is on; Ctrl+T in the app changes it
//! themes:
//!   mine:
//!     from: aurora       # start from a built-in, change only what is listed
//!     accent: "#ff9f43"
//!     wordmark:
//!       across: ["#ff9f43", "#ff6b6b"]
//! ```
//!
//! Jobs, as in the window: `accent` marks what is chosen, on or current;
//! `secondary` and `faint` are the grey of everything else; `highlight` is the
//! one row highlight shared by mouse and keyboard.

use std::collections::BTreeMap;
use std::path::PathBuf;

use ratatui::style::Color;
use serde::Deserialize;

pub type Rgb = [u8; 3];

/// One theme, every colour resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub name: String,
    pub bg: Rgb,
    pub ink: Rgb,
    pub dim: Rgb,
    pub faint: Rgb,
    pub lines: Rgb,
    /// The message box's fill; `None` draws the box as a line only.
    pub box_fill: Option<Rgb>,
    pub accent: Rgb,
    pub highlight: Rgb,
    pub highlight_ink: Rgb,
    pub wordmark: WordmarkColours,
}

/// How the big "aurora" is coloured.
#[derive(Debug, Clone, PartialEq)]
pub struct WordmarkColours {
    /// Left to right across the letters. Empty: use `down`.
    pub across: Vec<Rgb>,
    /// Top to bottom down the letters, when `across` is empty.
    pub down: Vec<Rgb>,
    /// 1 = full colour; lower mixes toward the background (a ghost).
    pub strength: f32,
    /// How far the bottom of the letters fades toward the background.
    pub fade: f32,
    /// The light that passes over the letters every 9 seconds.
    pub light: Rgb,
}

impl WordmarkColours {
    /// The colour of the pixel at `fx` across (0 left, 1 right) and `fy` down.
    pub fn at(&self, bg: Rgb, fx: f32, fy: f32) -> Rgb {
        let base = if self.across.is_empty() { along(&self.down, fy) } else { along(&self.across, fx) };
        mix(mix(bg, base, self.strength), bg, fy * self.fade)
    }
}

pub fn color(rgb: Rgb) -> Color {
    Color::Rgb(rgb[0], rgb[1], rgb[2])
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let one = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    [one(a[0], b[0]), one(a[1], b[1]), one(a[2], b[2])]
}

/// Evenly spaced stops; `f` from 0 to 1.
fn along(stops: &[Rgb], f: f32) -> Rgb {
    match stops.len() {
        0 => [0x80, 0x80, 0x80],
        1 => stops[0],
        n => {
            let pos = f.clamp(0.0, 1.0) * (n - 1) as f32;
            let i = (pos.floor() as usize).min(n - 2);
            mix(stops[i], stops[i + 1], pos - i as f32)
        }
    }
}

fn hex(s: &str) -> Option<Rgb> {
    let s = s.trim().trim_start_matches('#');
    // Six letters of plain text: anything else is not a colour, and cutting
    // it in twos could land inside a letter.
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

const fn rgb(v: u32) -> Rgb {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

/// The five built-ins, default first.
pub fn built_in() -> Vec<Theme> {
    let aurora_across = vec![rgb(0x2dd4bf), rgb(0x5eea9b), rgb(0x4aa3f0), rgb(0xa78bfa)];
    vec![
        Theme {
            name: "aurora".into(),
            bg: rgb(0x111316),
            ink: rgb(0xeef1f4),
            dim: rgb(0x9ba3ad),
            faint: rgb(0x6b737d),
            lines: rgb(0x283039),
            box_fill: Some(rgb(0x191d22)),
            accent: rgb(0x4aa3f0),
            highlight: rgb(0x152634),
            highlight_ink: rgb(0xeef1f4),
            wordmark: WordmarkColours {
                across: aurora_across.clone(),
                down: Vec::new(),
                strength: 1.0,
                fade: 0.55,
                light: rgb(0xf4fffb),
            },
        },
        Theme {
            name: "aurora-soft".into(),
            bg: rgb(0x131416),
            ink: rgb(0xeceef0),
            dim: rgb(0x9ea3a9),
            faint: rgb(0x6e737a),
            lines: rgb(0x2b2f35),
            box_fill: Some(rgb(0x1b1d21)),
            accent: rgb(0x4aa3f0),
            highlight: rgb(0x1a2530),
            highlight_ink: rgb(0xeceef0),
            wordmark: WordmarkColours {
                across: aurora_across,
                down: Vec::new(),
                strength: 0.42,
                fade: 0.45,
                light: rgb(0xdffcf3),
            },
        },
        Theme {
            name: "blue".into(),
            bg: rgb(0x121417),
            ink: rgb(0xeef2f6),
            dim: rgb(0x9aa4b0),
            faint: rgb(0x6c7682),
            lines: rgb(0x2a3340),
            box_fill: Some(rgb(0x1a1f26)),
            accent: rgb(0x4aa3f0),
            highlight: rgb(0x16283a),
            highlight_ink: rgb(0xeef2f6),
            wordmark: WordmarkColours {
                across: Vec::new(),
                down: vec![rgb(0x9cccf7), rgb(0x2f90eb), rgb(0x1a4e82)],
                strength: 1.0,
                fade: 0.0,
                light: rgb(0xe6f3ff),
            },
        },
        Theme {
            name: "teal".into(),
            bg: rgb(0x0f1514),
            ink: rgb(0xe9f2f0),
            dim: rgb(0x97a8a4),
            faint: rgb(0x677a76),
            lines: rgb(0x22322f),
            box_fill: Some(rgb(0x16201e)),
            accent: rgb(0x2dd4bf),
            highlight: rgb(0x12302b),
            highlight_ink: rgb(0xe9f2f0),
            wordmark: WordmarkColours {
                across: Vec::new(),
                down: vec![rgb(0x8ff0e0), rgb(0x2dd4bf), rgb(0x0f6e63)],
                strength: 1.0,
                fade: 0.0,
                light: rgb(0xeffffc),
            },
        },
        // The app's own ghost: ink 16% → 8% → 5% over the sheet.
        Theme {
            name: "graphite".into(),
            bg: rgb(0x141414),
            ink: rgb(0xf0f0f0),
            dim: rgb(0xa3a3a3),
            faint: rgb(0x7d7d7d),
            lines: rgb(0x3a3a3a),
            box_fill: None,
            accent: rgb(0xf0f0f0),
            highlight: rgb(0x262626),
            highlight_ink: rgb(0xf0f0f0),
            wordmark: WordmarkColours {
                across: Vec::new(),
                down: vec![rgb(0x373737), rgb(0x262626), rgb(0x1f1f1f)],
                strength: 1.0,
                fade: 0.0,
                light: rgb(0xd6d6d6),
            },
        },
    ]
}

// ── The user's file ──────────────────────────────────────────────────────────

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct File {
    theme: Option<String>,
    themes: BTreeMap<String, Spec>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Spec {
    from: Option<String>,
    background: Option<String>,
    text: Option<String>,
    secondary: Option<String>,
    faint: Option<String>,
    lines: Option<String>,
    box_fill: Option<String>,
    accent: Option<String>,
    highlight: Option<String>,
    highlight_text: Option<String>,
    wordmark: Option<WordmarkSpec>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WordmarkSpec {
    across: Option<Vec<String>>,
    down: Option<Vec<String>>,
    strength: Option<f32>,
    fade: Option<f32>,
    light: Option<String>,
}

/// Every theme on offer, which one is on, and anything wrong with the file.
#[derive(Debug, Clone)]
pub struct Themes {
    pub list: Vec<Theme>,
    pub current: usize,
    /// A problem reading the user's file, said once on screen. The app still
    /// runs on the built-ins: a typo in a colour must not stop it opening.
    pub problem: Option<String>,
    path: Option<PathBuf>,
}

/// `~/.aurora-agent/settings/terminal.yaml`.
pub fn file_path() -> Option<PathBuf> {
    Some(crate::paths::config_dir().join("terminal.yaml"))
}

impl Themes {
    pub fn load() -> Self {
        let path = file_path();
        let raw = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let mut themes = Self::from_yaml(raw.as_deref());
        themes.path = path;
        themes
    }

    /// From the file's text (`None`: there is no file).
    fn from_yaml(raw: Option<&str>) -> Self {
        let mut list = built_in();
        let mut problem = None;
        let file: File = match raw.map(serde_yaml::from_str::<File>) {
            None => File::default(),
            Some(Ok(file)) => file,
            Some(Err(error)) => {
                problem = Some(format!("terminal.yaml could not be read ({error}); using the built-in themes"));
                File::default()
            }
        };
        for (name, spec) in &file.themes {
            match resolve(name, spec, &list) {
                Ok(theme) => match list.iter().position(|t| t.name == theme.name) {
                    Some(i) => list[i] = theme,
                    None => list.push(theme),
                },
                Err(error) => problem = problem.or(Some(format!("terminal.yaml, theme “{name}”: {error}"))),
            }
        }
        let wanted = file.theme.as_deref().unwrap_or("aurora");
        let current = match list.iter().position(|t| t.name == wanted) {
            Some(i) => i,
            None => {
                problem = problem.or(Some(format!("terminal.yaml names a theme “{wanted}” that does not exist; using aurora")));
                0
            }
        };
        Self { list, current, problem, path: None }
    }

    /// The built-ins with no file behind them, so a test never reads or
    /// writes the user's own `terminal.yaml`.
    #[cfg(test)]
    pub fn load_for_tests() -> Self {
        Self::from_yaml(None)
    }

    pub fn theme(&self) -> &Theme {
        &self.list[self.current]
    }

    /// Switch to the next theme and remember it in the file. `Err` says why
    /// it could not be saved; the switch itself still happened.
    pub fn next(&mut self) -> Result<(), String> {
        self.current = (self.current + 1) % self.list.len();
        self.save()
    }

    /// Switch to the theme called `name` and remember it, as [`Self::next`]
    /// does. A name that is not in the list changes nothing.
    pub fn choose(&mut self, name: &str) -> Result<(), String> {
        match self.list.iter().position(|theme| theme.name == name) {
            Some(index) => {
                self.current = index;
                self.save()
            }
            None => Err(format!("there is no theme called {name}")),
        }
    }

    fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        let name = &self.theme().name;
        let existing = std::fs::read_to_string(path).ok();
        let text = with_theme_line(existing.as_deref(), name);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("could not save the theme: {e}"))?;
        }
        std::fs::write(path, text).map_err(|e| format!("could not save the theme to {}: {e}", path.display()))
    }
}

/// The file's text with its `theme:` line set to `name`, everything else kept
/// as written (comments included). A new file starts with a short guide.
fn with_theme_line(existing: Option<&str>, name: &str) -> String {
    let line = format!("theme: {name}");
    match existing {
        Some(text) if text.lines().any(|l| l.starts_with("theme:")) => {
            let mut out: Vec<String> =
                text.lines().map(|l| if l.starts_with("theme:") { line.clone() } else { l.to_string() }).collect();
            if text.ends_with('\n') {
                out.push(String::new());
            }
            out.join("\n")
        }
        Some(text) => format!("{line}\n{text}"),
        None => format!(
            "# Aurora terminal app.\n# Built-in themes: aurora, aurora-soft, blue, teal, graphite (Ctrl+T in the app).\n{line}\n\
             # Your own, starting from a built-in and changing only what you list:\n# themes:\n#   mine:\n\
             #     from: aurora\n#     accent: \"#ff9f43\"\n#     wordmark:\n#       across: [\"#ff9f43\", \"#ff6b6b\"]\n"
        ),
    }
}

/// The file's text with its top-level `key:` line set to `value`, everything
/// else kept as written. A key the file does not have yet goes on a new line
/// at the end; no file yet starts from the guide a first theme save writes.
pub(super) fn with_key_line(existing: Option<&str>, key: &str, value: &str) -> String {
    let (prefix, line) = (format!("{key}:"), format!("{key}: {value}"));
    let text = match existing {
        Some(text) => text.to_string(),
        None => with_theme_line(None, "aurora"),
    };
    if text.lines().any(|l| l.starts_with(&prefix)) {
        let mut out: Vec<String> = text.lines().map(|l| if l.starts_with(&prefix) { line.clone() } else { l.to_string() }).collect();
        if text.ends_with('\n') {
            out.push(String::new());
        }
        out.join("\n")
    } else if text.is_empty() || text.ends_with('\n') {
        format!("{text}{line}\n")
    } else {
        format!("{text}\n{line}\n")
    }
}

fn resolve(name: &str, spec: &Spec, built: &[Theme]) -> Result<Theme, String> {
    let base_name = spec.from.as_deref().unwrap_or("aurora");
    let mut theme = built
        .iter()
        .find(|t| t.name == base_name)
        .cloned()
        .ok_or_else(|| format!("`from: {base_name}` is not a built-in theme"))?;
    theme.name = name.to_string();
    let colour = |field: &str, value: &Option<String>, slot: &mut Rgb| -> Result<(), String> {
        if let Some(v) = value {
            *slot = hex(v).ok_or_else(|| format!("`{field}: {v}` is not a colour like \"#4aa3f0\""))?;
        }
        Ok(())
    };
    colour("background", &spec.background, &mut theme.bg)?;
    colour("text", &spec.text, &mut theme.ink)?;
    colour("secondary", &spec.secondary, &mut theme.dim)?;
    colour("faint", &spec.faint, &mut theme.faint)?;
    colour("lines", &spec.lines, &mut theme.lines)?;
    colour("accent", &spec.accent, &mut theme.accent)?;
    colour("highlight", &spec.highlight, &mut theme.highlight)?;
    colour("highlight-text", &spec.highlight_text, &mut theme.highlight_ink)?;
    if let Some(v) = &spec.box_fill {
        theme.box_fill = if v.trim() == "none" {
            None
        } else {
            Some(hex(v).ok_or_else(|| format!("`box-fill: {v}` is not a colour (or `none`)"))?)
        };
    }
    if let Some(w) = &spec.wordmark {
        let list = |field: &str, values: &Vec<String>| -> Result<Vec<Rgb>, String> {
            values.iter().map(|v| hex(v).ok_or_else(|| format!("wordmark `{field}` has `{v}`, not a colour"))).collect()
        };
        if let Some(across) = &w.across {
            theme.wordmark.across = list("across", across)?;
        }
        if let Some(down) = &w.down {
            theme.wordmark.down = list("down", down)?;
            if w.across.is_none() {
                theme.wordmark.across.clear();
            }
        }
        if let Some(s) = w.strength {
            theme.wordmark.strength = s.clamp(0.0, 1.0);
        }
        if let Some(f) = w.fade {
            theme.wordmark.fade = f.clamp(0.0, 1.0);
        }
        colour("wordmark light", &w.light, &mut theme.wordmark.light)?;
    }
    Ok(theme)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_file_means_aurora_on_and_no_problem() {
        let themes = Themes::from_yaml(None);
        assert_eq!(themes.theme().name, "aurora");
        assert!(themes.problem.is_none());
        assert_eq!(themes.list.len(), 5);
    }

    #[test]
    fn a_custom_theme_starts_from_a_built_in_and_changes_only_what_it_lists() {
        let themes = Themes::from_yaml(Some(
            "theme: mine\nthemes:\n  mine:\n    from: teal\n    accent: \"#ff9f43\"\n    wordmark:\n      across: [\"#ff9f43\", \"#ff6b6b\"]\n",
        ));
        let mine = themes.theme();
        assert_eq!(mine.name, "mine");
        assert_eq!(mine.accent, [0xff, 0x9f, 0x43]);
        assert_eq!(mine.bg, built_in()[3].bg, "the rest is teal's");
        assert_eq!(mine.wordmark.across.len(), 2);
        assert!(themes.problem.is_none());
    }

    #[test]
    fn a_bad_file_or_colour_is_said_and_the_app_still_opens() {
        let broken = Themes::from_yaml(Some("theme: [unclosed"));
        assert_eq!(broken.theme().name, "aurora");
        assert!(broken.problem.as_deref().unwrap().contains("terminal.yaml"));
        let bad_colour = Themes::from_yaml(Some("themes:\n  x:\n    accent: blue\n"));
        assert!(bad_colour.problem.as_deref().unwrap().contains("not a colour"), "{:?}", bad_colour.problem);
        let missing = Themes::from_yaml(Some("theme: nope\n"));
        assert_eq!(missing.theme().name, "aurora");
        assert!(missing.problem.as_deref().unwrap().contains("nope"));
    }

    #[test]
    fn a_colour_that_is_not_six_plain_letters_is_refused_not_cut() {
        assert_eq!(hex("#4aa3f0"), Some([0x4a, 0xa3, 0xf0]));
        assert_eq!(hex("#€abc"), None, "six bytes, but not six letters");
        assert_eq!(hex("#12345"), None);
    }

    #[test]
    fn saving_the_theme_keeps_the_rest_of_the_file() {
        let text = "# mine\ntheme: aurora\nthemes:\n  a:\n    from: blue\n";
        assert_eq!(with_theme_line(Some(text), "teal"), "# mine\ntheme: teal\nthemes:\n  a:\n    from: blue\n");
        assert!(with_theme_line(None, "blue").contains("\ntheme: blue\n"));
        assert_eq!(with_theme_line(Some("themes: {}\n"), "blue"), "theme: blue\nthemes: {}\n");
    }

    #[test]
    fn the_aurora_wordmark_runs_teal_to_violet_and_darkens_downward() {
        let t = &built_in()[0];
        assert_eq!(t.wordmark.at(t.bg, 0.0, 0.0), [0x2d, 0xd4, 0xbf]);
        assert_eq!(t.wordmark.at(t.bg, 1.0, 0.0), [0xa7, 0x8b, 0xfa]);
        let bottom = t.wordmark.at(t.bg, 0.0, 1.0);
        assert!(bottom[1] < 0xd4, "the bottom is darker: {bottom:?}");
    }
}
