//! The command center shortcut as today's `command-shortcut.ts` writes it
//! ("Mod+Shift+P"), so a shortcut recorded here works in today's window.

use gpui_kit::Keystroke;

pub(crate) const DEFAULT: &str = "Mod+K";

/// GPUI's key name as a web page names the same key.
fn web_name(key: &str) -> String {
    match key {
        "space" => "Space".into(),
        "enter" => "Enter".into(),
        "tab" => "Tab".into(),
        "escape" => "Escape".into(),
        "backspace" => "Backspace".into(),
        "delete" => "Delete".into(),
        "insert" => "Insert".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "up" => "ArrowUp".into(),
        "down" => "ArrowDown".into(),
        "left" => "ArrowLeft".into(),
        "right" => "ArrowRight".into(),
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        key if key.chars().count() == 1 => key.to_uppercase(),
        key if is_function_key(key) => key.to_uppercase(),
        key => key.into(),
    }
}

fn is_function_key(key: &str) -> bool {
    key.strip_prefix(['f', 'F'])
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=12).contains(&n))
}

/// The shortcut a key press records, or `None` for one that cannot be a
/// shortcut (a lone letter, a lone modifier).
pub(crate) fn from_keystroke(stroke: &Keystroke) -> Option<String> {
    let key = stroke.key.as_str();
    if matches!(key, "control" | "ctrl" | "alt" | "shift" | "platform" | "cmd" | "win" | "function") {
        return None;
    }
    let name = web_name(key);
    let m = stroke.modifiers;
    let held = [
        (m.control || m.platform, "Mod"),
        (m.alt, "Alt"),
        (m.shift, "Shift"),
    ];
    let mut parts: Vec<&str> = held.iter().filter(|(on, _)| *on).map(|(_, n)| *n).collect();
    if parts.is_empty() && !is_function_key(key) {
        return None;
    }
    parts.push(&name);
    Some(parts.join("+"))
}

/// How it is written on screen.
pub(crate) fn shown(shortcut: &str) -> String {
    let command = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" };
    shortcut
        .split('+')
        .map(|part| if part == "Mod" { command } else { part })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(text: &'static str) -> Option<String> {
        from_keystroke(&Keystroke::parse(text).expect("a keystroke"))
    }

    #[test]
    fn writes_it_as_todays_window_does() {
        assert_eq!(record("ctrl-k").as_deref(), Some("Mod+K"));
        assert_eq!(record("ctrl-alt-shift-p").as_deref(), Some("Mod+Alt+Shift+P"));
        assert_eq!(record("alt-space").as_deref(), Some("Alt+Space"));
        assert_eq!(record("ctrl-up").as_deref(), Some("Mod+ArrowUp"));
        assert_eq!(record("f7").as_deref(), Some("F7"));
    }

    #[test]
    fn a_lone_letter_is_not_a_shortcut() {
        assert_eq!(record("k"), None);
        assert_eq!(record("enter"), None);
    }

    #[test]
    fn reads_back_in_plain_names() {
        if !cfg!(target_os = "macos") {
            assert_eq!(shown("Mod+Shift+P"), "Ctrl+Shift+P");
        }
    }
}
