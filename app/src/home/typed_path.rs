//! A folder path typed or pasted into the project filter
//! (`lib/workspace/typed-path.ts` and `project-order.ts`).

/// The text without the quotes Explorer's "Copy as path" wraps it in.
fn unquote(text: &str) -> &str {
    let text = text.trim();
    for quote in ['"', '\''] {
        if let Some(inside) = text.strip_prefix(quote).and_then(|t| t.strip_suffix(quote)) {
            return inside.trim();
        }
    }
    text
}

fn joined(text: &str, with: &str) -> String {
    text.split(['\\', '/'])
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(with)
}

/// The absolute folder path `text` names, as Aurora stores a project root, or
/// `None` when it is not one (then it is a filter word).
pub fn typed_folder_path(text: &str) -> Option<String> {
    let raw = unquote(text);
    let mut chars = raw.chars();
    let (first, second, third) = (chars.next()?, chars.next(), chars.next());
    let slash = |c: Option<char>| matches!(c, Some('\\' | '/'));
    if first.is_ascii_alphabetic() && second == Some(':') && slash(third) {
        let rest = joined(&raw[2..], "\\");
        return Some(format!("{}:\\{rest}", first.to_ascii_uppercase()));
    }
    if slash(Some(first)) && slash(second) {
        let rest = joined(raw, "\\");
        // A share needs a machine and a name.
        return rest.contains('\\').then(|| format!("\\\\{rest}"));
    }
    if first == '/' && second.is_some() {
        return Some(format!("/{}", joined(raw, "/")));
    }
    None
}

/// One spelling for comparing and matching paths. Never shown, never stored.
pub fn path_key(text: &str) -> String {
    let mut key = unquote(text).replace('\\', "/").to_lowercase();
    while key.contains("//") {
        key = key.replace("//", "/");
    }
    key.trim_end_matches('/').to_string()
}

/// The last two folders above the project, `…/a/b`.
pub fn short_parent(path: &str) -> String {
    let parts: Vec<&str> = path.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
    let Some((_, parent)) = parts.split_last() else {
        return String::new();
    };
    if parent.len() > 2 {
        format!("…/{}", parent[parent.len() - 2..].join("/"))
    } else {
        parent.join("/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_read_as_typed_and_words_are_not() {
        assert_eq!(typed_folder_path("\"c:/a//b/\"").as_deref(), Some("C:\\a\\b"));
        assert_eq!(typed_folder_path("D:\\").as_deref(), Some("D:\\"));
        assert_eq!(typed_folder_path("\\\\box\\share\\x").as_deref(), Some("\\\\box\\share\\x"));
        assert_eq!(typed_folder_path("/srv/app/").as_deref(), Some("/srv/app"));
        assert_eq!(typed_folder_path("aurora"), None);
        assert_eq!(typed_folder_path("C:"), None);
        assert_eq!(typed_folder_path(""), None);
    }

    #[test]
    fn the_same_folder_whatever_the_slashes_or_case() {
        assert_eq!(path_key("'E:\\Work\\App\\'"), path_key("e:/work/app"));
    }

    #[test]
    fn the_parent_is_short() {
        assert_eq!(short_parent("E:\\a\\b\\c\\app"), "…/b/c");
        assert_eq!(short_parent("E:\\app"), "E:");
        assert_eq!(short_parent("app"), "");
    }
}
