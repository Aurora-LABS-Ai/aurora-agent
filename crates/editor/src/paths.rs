//! Names and places: which tab a path belongs to, what language it is in and
//! how it is shown.

/// Two spellings of one file give one key, so it has one tab. Windows ignores
/// case and takes either slash.
pub fn key(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "." => {}
            ".." if parts.len() > 1 => {
                parts.pop();
            }
            "" if !parts.is_empty() && parts.last() != Some(&"") => {}
            _ => parts.push(part),
        }
    }
    let joined = parts.join("/");
    if cfg!(windows) {
        joined.to_lowercase()
    } else {
        joined
    }
}

pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The folder part shown before the name, relative to the project when the file
/// is inside it. Ends with a slash, or is empty.
pub fn folder_shown(path: &str, root: Option<&str>) -> String {
    let path = path.replace('\\', "/");
    let shown = root
        .map(|root| format!("{}/", root.replace('\\', "/").trim_end_matches('/')))
        .and_then(|root| {
            let start = path.get(..root.len())?;
            start
                .eq_ignore_ascii_case(&root)
                .then(|| path[root.len()..].to_string())
        })
        .unwrap_or(path);
    shown
        .rfind('/')
        .map_or_else(String::new, |i| shown[..=i].to_string())
}

fn extension(path: &str) -> String {
    let name = file_name(path);
    name.rsplit_once('.')
        .map_or_else(String::new, |(_, ext)| ext.to_ascii_lowercase())
}

/// The token the highlighter is asked for, and the name shown at the bottom.
pub fn language(path: &str) -> (String, &'static str) {
    let name = file_name(path);
    let ext = extension(path);
    let (token, label): (&str, &'static str) = match name {
        "Makefile" | "makefile" => ("Makefile", "Makefile"),
        "Dockerfile" => ("dockerfile", "Dockerfile"),
        "CMakeLists.txt" => ("cmake", "CMake"),
        _ => match ext.as_str() {
            "rs" => ("rs", "Rust"),
            "ts" | "mts" | "cts" => ("ts", "TypeScript"),
            "tsx" => ("tsx", "TypeScript JSX"),
            "js" | "mjs" | "cjs" => ("js", "JavaScript"),
            "jsx" => ("jsx", "JavaScript JSX"),
            "py" | "pyw" | "pyi" => ("py", "Python"),
            "c" => ("c", "C"),
            "h" | "cpp" | "cc" | "cxx" | "hpp" | "hxx" => ("cpp", "C++"),
            "cs" => ("cs", "C#"),
            "go" => ("go", "Go"),
            "java" => ("java", "Java"),
            "kt" | "kts" => ("kt", "Kotlin"),
            "swift" => ("swift", "Swift"),
            "dart" => ("dart", "Dart"),
            "rb" => ("rb", "Ruby"),
            "php" => ("php", "PHP"),
            "lua" => ("lua", "Lua"),
            "sh" | "bash" | "zsh" => ("sh", "Shell"),
            "ps1" | "psm1" => ("ps1", "PowerShell"),
            "bat" | "cmd" => ("bat", "Batch"),
            "json" | "jsonc" | "jsonl" => ("json", "JSON"),
            "toml" => ("toml", "TOML"),
            "yaml" | "yml" => ("yaml", "YAML"),
            "xml" | "plist" | "csproj" | "svg" => ("xml", "XML"),
            "html" | "htm" => ("html", "HTML"),
            "css" => ("css", "CSS"),
            "scss" => ("scss", "SCSS"),
            "less" => ("less", "Less"),
            "md" | "markdown" | "mdx" | "mdown" | "mkd" | "mkdn" => ("md", "Markdown"),
            "sql" => ("sql", "SQL"),
            "ini" | "cfg" | "conf" | "env" => ("ini", "Ini"),
            "diff" | "patch" => ("diff", "Diff"),
            "txt" | "log" | "" => ("text", "Plain text"),
            _ => ("", "Plain text"),
        },
    };
    let token = if token.is_empty() { ext } else { token.into() };
    (token, label)
}

pub fn is_markdown(path: &str) -> bool {
    matches!(
        extension(path).as_str(),
        "md" | "markdown" | "mdx" | "mdown" | "mkd" | "mkdn"
    )
}

/// The file a relative link in `from` points at, or `None` for a web address
/// or a place in the same page.
#[cfg_attr(not(feature = "panel"), allow(dead_code))]
pub fn linked_file(from: &str, href: &str) -> Option<String> {
    let href = href.split(['#', '?']).next().unwrap_or_default();
    // A scheme of two letters or more: a drive letter is not one.
    let scheme = href.split_once(':').is_some_and(|(s, _)| s.len() > 1);
    if href.is_empty() || scheme {
        return None;
    }
    let href = href.replace("%20", " ");
    if href.starts_with(['/', '\\']) || href.get(1..2) == Some(":") {
        return Some(href);
    }
    let folder = &from[..from.rfind(['/', '\\']).map_or(0, |i| i + 1)];
    let separator = if from.contains('\\') { "\\" } else { "/" };
    let mut parts: Vec<&str> = folder.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    for part in href.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    let root = if from.starts_with(['/', '\\']) {
        separator
    } else {
        ""
    };
    Some(format!("{root}{}", parts.join(separator)))
}

/// What kind of picture the window can draw, by the file's ending.
pub fn picture(path: &str) -> Option<gpui_kit::ImageFormat> {
    use gpui_kit::ImageFormat as F;
    Some(match extension(path).as_str() {
        "png" => F::Png,
        "jpg" | "jpeg" => F::Jpeg,
        "gif" => F::Gif,
        "webp" => F::Webp,
        "bmp" => F::Bmp,
        "svg" => F::Svg,
        "tif" | "tiff" => F::Tiff,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_file_has_one_key() {
        assert_eq!(key("D:\\demo\\a\\..\\src\\main.rs"), key("D:/demo//src/./main.rs"));
        assert_eq!(key("/home/a/b"), "/home/a/b");
        assert_eq!(key("\\\\server\\share\\x"), "//server/share/x");
    }

    #[test]
    fn the_folder_is_shown_from_the_project() {
        assert_eq!(folder_shown("D:\\demo\\src\\a.rs", Some("d:/demo")), "src/");
        assert_eq!(folder_shown("D:\\demo\\a.rs", Some("D:\\demo\\")), "");
        assert_eq!(folder_shown("E:\\x\\a.rs", Some("D:\\demo")), "E:/x/");
        assert_eq!(folder_shown("/é", Some("/abc")), "/");
    }

    #[test]
    fn languages_and_pictures_are_known_by_name() {
        assert_eq!(language("a/b/Main.TSX"), ("tsx".into(), "TypeScript JSX"));
        assert_eq!(language("x/Makefile").1, "Makefile");
        assert_eq!(language("x/y.zig"), ("zig".into(), "Plain text"));
        assert!(picture("a.PNG").is_some() && picture("a.rs").is_none());
    }
}

#[cfg(test)]
mod link_tests {
    use super::*;

    #[test]
    fn links_open_from_the_folder_of_the_page() {
        assert!(is_markdown("a/README.MD") && !is_markdown("a.rs"));
        let from = "D:\\demo\\docs\\a.md";
        assert_eq!(linked_file(from, "b%20c.md#part"), Some("D:\\demo\\docs\\b c.md".into()));
        assert_eq!(linked_file(from, "../src/main.rs"), Some("D:\\demo\\src\\main.rs".into()));
        assert_eq!(linked_file("/h/a.md", "./b.md"), Some("/h/b.md".into()));
        assert_eq!(linked_file(from, "https://example.com"), None);
        assert_eq!(linked_file(from, "mailto:a@b"), None);
        assert_eq!(linked_file(from, "#top"), None);
    }
}
