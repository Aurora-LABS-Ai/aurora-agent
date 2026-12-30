//! No crate but the theme writes a colour, font name, text size, corner radius or
//! duration, or keeps a style module of its own. Scans `src` and `examples` of `app` and `crates/*`, except `theme/`.
//!
//! A line that carries a time which is not motion (a network timeout) may end in
//! `// theme-exempt: <why>`.

use std::fs;
use std::path::{Path, PathBuf};

/// Text that is wrong wherever it appears in code.
const ANYWHERE: &[(&str, &str)] = &[
    ("rgb(", "colour"),
    ("rgba(", "colour"),
    ("hsl(", "colour"),
    ("hsla(", "colour"),
    ("gpui::black()", "colour"),
    ("gpui::white()", "colour"),
    ("gpui::red()", "colour"),
    ("gpui::green()", "colour"),
    ("gpui::blue()", "colour"),
    ("gpui::yellow()", "colour"),
    // Whole names in quotes, so "Interface font" is not the face Inter.
    ("\"Segoe UI\"", "font name"),
    ("\"Segoe UI Variable\"", "font name"),
    ("\"Segoe UI Variable Text\"", "font name"),
    ("\"Segoe UI Variable Display\"", "font name"),
    ("\"Consolas\"", "font name"),
    ("\"Cascadia Code\"", "font name"),
    ("\"Cascadia Mono\"", "font name"),
    ("\"Inter\"", "font name"),
    ("\"Inter Variable\"", "font name"),
    ("\"IBM Plex Sans\"", "font name"),
    ("\"Geist\"", "font name"),
    ("\"Geist Mono\"", "font name"),
    ("\"Arial\"", "font name"),
    ("\"Menlo\"", "font name"),
    ("\"JetBrains Mono\"", "font name"),
    (".text_xs()", "text size"),
    (".text_sm()", "text size"),
    (".text_base()", "text size"),
    (".text_lg()", "text size"),
    (".text_xl()", "text size"),
    (".text_2xl()", "text size"),
    (".text_3xl()", "text size"),
    ("FontWeight(", "font weight"),
    ("FontWeight::", "font weight"),
    ("cubic_bezier(", "motion curve"),
];

/// Calls that are wrong when their argument is a written number. Zero is always
/// fine, and so is 1 for opacity: those say "none" and "fully shown".
const WITH_NUMBER: &[(&str, &str)] = &[
    ("px(", "size"),
    ("rems(", "size"),
    ("opacity(", "opacity"),
    ("from_millis(", "duration"),
    ("from_secs(", "duration"),
    ("from_secs_f32(", "duration"),
    ("from_secs_f64(", "duration"),
    ("from_micros(", "duration"),
];

/// Files and modules a second source of style would hide in.
const FORBIDDEN_MODULES: &[&str] = &["metrics", "style", "styles", "colors", "fonts", "theme"];

fn number_argument(code: &str, needle: &str, what: &str) -> bool {
    code.match_indices(needle).any(|(at, _)| {
        // `px(` must be its own word: not `to_px(` or `max_px(`.
        let joined = code[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        if joined && !needle.starts_with("from_") {
            return false;
        }
        let number: String = code[at + needle.len()..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        match number.parse::<f64>() {
            Ok(value) => value != 0.0 && !(what == "opacity" && value == 1.0),
            Err(_) => false,
        }
    })
}

/// Helpers that round a corner with a size of gpui's own.
fn is_rounding_literal(line: &str) -> Option<&'static str> {
    let mut rest = line;
    while let Some(at) = rest.find(".rounded") {
        let after = &rest[at + ".rounded".len()..];
        let name: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let argument = after[name.len()..].strip_prefix('(').unwrap_or("");
        if name.ends_with("_sm")
            || name.ends_with("_md")
            || name.ends_with("_lg")
            || name.ends_with("_xl")
            || name.ends_with("_2xl")
            || name.ends_with("_full")
            || argument.starts_with("px(")
            || argument.starts_with("rems(")
        {
            // `px(theme::X)` is allowed; only a written number is not.
            let number = argument
                .split_once('(')
                .is_some_and(|(_, a)| a.starts_with(|c: char| c.is_ascii_digit()));
            if number || !argument.starts_with(|c: char| c.is_ascii_alphabetic()) {
                return Some("corner radius");
            }
        }
        rest = after;
    }
    None
}

/// A `0x2f90eb`, `0x2f90ebff` or `"#2f90eb"` colour.
fn is_hex_colour(line: &str) -> bool {
    let hex_run = |s: &str| s.chars().take_while(|c| c.is_ascii_hexdigit()).count();
    let zero_x = line
        .match_indices("0x")
        .any(|(at, _)| matches!(hex_run(&line[at + 2..]), 6 | 8));
    let hash = line.match_indices("\"#").any(|(at, _)| {
        let after = &line[at + 2..];
        let n = hex_run(after);
        matches!(n, 3 | 4 | 6 | 8) && after[n..].starts_with('"')
    });
    zero_x || hash
}

fn offence(line: &str) -> Option<&'static str> {
    if line.contains("theme-exempt:") {
        return None;
    }
    let code = line.trim_start();
    if code.starts_with("//") {
        return None;
    }
    let code = code.split(" // ").next().unwrap_or(code);
    for (needle, what) in ANYWHERE {
        if code.contains(needle) {
            return Some(what);
        }
    }
    for (needle, what) in WITH_NUMBER {
        if number_argument(code, needle, what) {
            return Some(what);
        }
    }
    if let Some(name) = code.strip_prefix("mod ").or_else(|| code.strip_prefix("pub mod ")) {
        let name = name.trim_end_matches([';', '{', ' ']);
        if FORBIDDEN_MODULES.contains(&name) {
            return Some("a second style module");
        }
    }
    if code.contains("OPACITY: f32 =") {
        return Some("opacity");
    }
    if is_hex_colour(code) {
        return Some("colour");
    }
    is_rounding_literal(code)
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Whether the file's package depends on gpui-kit.
fn draws_a_window(file: &Path) -> bool {
    file.ancestors()
        .find_map(|folder| fs::read_to_string(folder.join("Cargo.toml")).ok())
        .is_some_and(|manifest| manifest.contains("gpui"))
}

#[test]
fn only_the_theme_writes_colours_fonts_sizes_corners_and_durations() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let root = crates.parent().unwrap();
    let mut packages: Vec<PathBuf> = fs::read_dir(crates).unwrap().flatten().map(|entry| entry.path()).collect();
    packages.push(root.join("app"));
    let mut files = Vec::new();
    for package in packages {
        if package.ends_with("theme") {
            continue;
        }
        rust_files(&package.join("src"), &mut files);
        rust_files(&package.join("examples"), &mut files);
    }
    assert!(files.iter().any(|file| file.starts_with(root.join("app"))), "the window itself was not scanned");

    let mut found = Vec::new();
    for file in &files {
        // A lab's page under test is what it loads, not the window's look.
        if file.components().any(|part| part.as_os_str() == "lab") {
            continue;
        }
        let text = fs::read_to_string(file).unwrap();
        // A time in a crate that draws nothing is a timeout, not motion, and so
        // are the times and sizes of a test (`tests.rs`, `tests_*.rs`, `*_tests.rs`,
        // and what is in a `tests` folder).
        let test_file = file.components().any(|part| part.as_os_str() == "tests")
            || file
                .file_stem()
                .and_then(|stem| stem.to_str())
                .is_some_and(|stem| stem == "tests" || stem.starts_with("tests_") || stem.ends_with("_tests"));
        let draws = draws_a_window(file);
        if file
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| FORBIDDEN_MODULES.contains(&stem))
        {
            let shown = file.strip_prefix(root).unwrap_or(file).display();
            found.push(format!("{shown}: a second style module: move it into theme/src/lib.rs"));
        }
        for (number, line) in text.lines().enumerate() {
            let exempt = |what: &&str| test_file && matches!(*what, "duration" | "size");
            if let Some(what) = offence(line).filter(|what| (draws || *what != "duration") && !exempt(what)) {
                let shown = file.strip_prefix(root).unwrap_or(file).display();
                found.push(format!("{shown}:{}: {what}: {}", number + 1, line.trim()));
            }
        }
    }
    println!("{} files scanned", files.len());
    assert!(found.is_empty(), "\n{}\n", found.join("\n"));
}

#[test]
fn the_scan_sees_what_it_is_meant_to() {
    for bad in [
        "div().bg(rgb(0x181818))",
        "let c = 0x2f90eb;",
        "let c = \"#fff\";",
        ".font_family(\"Segoe UI\")",
        "let face = \"Inter\";",
        "let face = \"Inter Variable\";",
        ".text_size(px(13.))",
        ".text_sm()",
        ".rounded(px(8.))",
        ".rounded_md()",
        ".rounded_t_lg()",
        "Duration::from_millis(200)",
        "px(1.)",
        "const W: Pixels = px(200.);",
        ".opacity(0.35)",
        "mod metrics;",
        "const DIM_OPACITY: f32 = 0.5;",
    ] {
        assert!(offence(bad).is_some(), "missed: {bad}");
    }
    for good in [
        ".bg(t.color.rail)",
        ".rounded(theme::RADIUS_MD)",
        ".rounded_tr(theme::RADIUS_LG)",
        ".text_size(t.font.ui)",
        "Duration::from_millis(ms)",
        "label(\"Interface font\")",
        "label(\"Interface text size\")",
        ".offset(px(0.))",
        ".opacity(1.)",
        ".opacity(0.)",
        "window.to_px(2)",
        ".gap(theme::space::S2)",
        "// was #2f90eb",
        "Duration::from_secs(30) // theme-exempt: request timeout",
    ] {
        assert_eq!(offence(good), None, "wrongly flagged: {good}");
    }
}
