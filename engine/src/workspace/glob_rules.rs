//! Globs that must not switch `.gitignore` off.
//!
//! ripgrep reads `--glob` as "take this even if it is ignored or hidden". A
//! pattern that also matches folders (`**/*`) therefore opened `node_modules`
//! and `.git`, while `**/*.js` beside it did not (native dogfood 2026-12-29,
//! F6). Such a pattern is not handed to ripgrep here: ripgrep lists what the
//! ignore rules leave, and [`Shape`] picks from that by the same glob rules.

use std::path::Path;

use ignore::overrides::{Override, OverrideBuilder};

/// Never walked unless the pattern names it.
pub(crate) const NOT_GIT: &str = "!.git";

/// The part after the last `/` that is not inside `{…}`.
fn last_part(pattern: &str) -> &str {
    let mut depth = 0_usize;
    let mut start = 0;
    for (at, letter) in pattern.char_indices() {
        match letter {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '/' if depth == 0 => start = at + 1,
            _ => {}
        }
    }
    &pattern[start..]
}

/// Whether the pattern spells out the file it wants (`.env`, `**/.env*`,
/// `src/main.rs`). Asking for a file by name finds it even when it is ignored.
pub(crate) fn names_its_file(pattern: &str) -> bool {
    let last = last_part(pattern);
    !last.is_empty() && (last.starts_with('.') && !matches!(last, ".*" | ".**") || !last.contains(['*', '?', '[']))
}

/// Whether the pattern itself reaches into a dot folder or for a dot file.
pub(crate) fn names_hidden(pattern: &str) -> bool {
    pattern
        .split(['/', '{', ','])
        .any(|part| part.starts_with('.') && part != "." && part != "..")
}

/// Whether the pattern is about git's own folder.
pub(crate) fn names_git(pattern: &str) -> bool {
    pattern.split('/').any(|part| part == ".git")
}

/// Whether the pattern ends in nothing but wildcards (`**/*`, `src/**`, `*.*`),
/// and so matches every folder it meets.
pub(crate) fn matches_everything(pattern: &str) -> bool {
    let last = last_part(pattern);
    !pattern.starts_with('!') && last.contains('*') && last.chars().all(|c| matches!(c, '*' | '?' | '.'))
}

/// A set of globs asked about one path at a time, with ripgrep's own rules: a
/// later glob wins, and `!` leaves out.
pub(crate) struct Shape(Override);

impl Shape {
    /// `root` is the folder the globs start from. An invalid glob is an error in
    /// ripgrep's own words.
    pub(crate) fn new<'a>(root: &Path, patterns: impl IntoIterator<Item = &'a str>) -> Result<Self, String> {
        let mut builder = OverrideBuilder::new(root);
        for pattern in patterns {
            builder.add(pattern).map_err(|error| error.to_string())?;
        }
        builder.build().map(Self).map_err(|error| error.to_string())
    }

    /// `file` is a file under `root`, relative to it.
    pub(crate) fn takes(&self, file: &str) -> bool {
        let file = file.strip_prefix("./").or_else(|| file.strip_prefix(".\\")).unwrap_or(file);
        !self.0.matched(file, false).is_ignore()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_is_read_by_its_last_part() {
        for everything in ["**/*", "*", "**", "src/**/*", "src/**", "*.*"] {
            assert!(matches_everything(everything), "{everything}");
            assert!(!names_its_file(everything), "{everything}");
        }
        for some in ["**/*.rs", "*.{ts,tsx}", "src/**/use*.ts", "!**/*", "src/main.rs", "a{b/c,d}*.x"] {
            assert!(!matches_everything(some), "{some}");
        }
        for named in [".env", "**/.env*", "src/main.rs", "{.env,.env.local}", ".github/workflows/ci.yml"] {
            assert!(names_its_file(named), "{named}");
        }
        for shaped in ["**/*.log", "test_*.py", "src/", ".*", ".github/**/*"] {
            assert!(!names_its_file(shaped), "{shaped}");
        }
    }

    #[test]
    fn a_dot_in_the_pattern_asks_for_hidden_files_and_only_a_leading_one() {
        for hidden in [".env", ".github/**/*", "a/.x/*.json", "{.env,b}", ".*"] {
            assert!(names_hidden(hidden), "{hidden}");
        }
        for plain in ["**/*.rs", "./src/*.rs", "../x", "*.{ts,tsx}", "a.b/c"] {
            assert!(!names_hidden(plain), "{plain}");
        }
        assert!(names_git(".git/config") && names_git("a/.git/**"));
        assert!(!names_git(".gitignore") && !names_git("**/*"));
    }

    #[test]
    fn the_shape_follows_ripgreps_rules() {
        let root = Path::new("root");
        let every = Shape::new(root, ["src/**/*"]).unwrap();
        assert!(every.takes("src/a/b.ts") && every.takes("./src/b.ts") && !every.takes("docs/a.md"));
        // No slash: any folder.
        let logs = Shape::new(root, ["*.log"]).unwrap();
        assert!(logs.takes("a/b/x.log") && !logs.takes("a/b/x.txt"));
        // A later glob wins.
        let but = Shape::new(root, ["**/*", "!**/test/**"]).unwrap();
        assert!(but.takes("src/a.ts") && !but.takes("src/test/a.ts"));
        assert!(Shape::new(root, ["*.{ts"]).is_err());
    }
}
