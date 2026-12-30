//! The command center's key as chosen in Preferences → General, saved the way
//! today's window writes it ("Mod+Shift+P").

use gpui_kit::{Action, App, Global, KeyBinding, NoAction};

use super::CommandCenter;
use crate::app_log;

/// What the command center opens with until something else is saved.
const DEFAULT: &str = "ctrl-k";

/// The key bound now.
struct Bound(String);

impl Global for Bound {}

/// GPUI's name for a saved shortcut; `None` for one that names no key.
fn keys(saved: &str) -> Option<String> {
    let mut held = String::new();
    let mut key = None;
    for part in saved.split('+') {
        match part {
            "Mod" => held.push_str("ctrl-"),
            "Alt" => held.push_str("alt-"),
            "Shift" => held.push_str("shift-"),
            "ArrowUp" => key = Some("up".to_string()),
            "ArrowDown" => key = Some("down".to_string()),
            "ArrowLeft" => key = Some("left".to_string()),
            "ArrowRight" => key = Some("right".to_string()),
            "" => return None,
            name => key = Some(name.to_lowercase()),
        }
    }
    Some(format!("{held}{}", key?))
}

fn binding(keys: &str, action: Box<dyn Action>, cx: &App) -> Option<KeyBinding> {
    KeyBinding::load(keys, action, None, false, None, cx)
        .map_err(|error| app_log::warn(&format!("the shortcut was not bound: {error}")))
        .ok()
}

/// Open the command center with `saved` from now on (empty or unreadable: the
/// default), and no longer with the key bound before.
pub fn use_shortcut(saved: &str, cx: &mut App) {
    let wanted = keys(saved).unwrap_or_else(|| DEFAULT.to_string());
    let bound = cx.try_global::<Bound>().map_or(DEFAULT, |bound| bound.0.as_str()).to_string();
    if bound == wanted {
        return;
    }
    // One GPUI cannot read leaves the key as it is. A later binding wins over
    // an earlier one.
    let Some(new) = binding(&wanted, Box::new(CommandCenter), cx) else {
        return;
    };
    let old = binding(&bound, Box::new(NoAction {}), cx);
    cx.bind_keys(old.into_iter().chain([new]));
    cx.set_global(Bound(wanted));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todays_writing_is_read() {
        assert_eq!(keys("Mod+K").as_deref(), Some("ctrl-k"));
        assert_eq!(keys("Mod+Alt+Shift+P").as_deref(), Some("ctrl-alt-shift-p"));
        assert_eq!(keys("Alt+Space").as_deref(), Some("alt-space"));
        assert_eq!(keys("Mod+ArrowUp").as_deref(), Some("ctrl-up"));
        assert_eq!(keys("F7").as_deref(), Some("f7"));
        assert_eq!(keys(""), None);
        assert_eq!(keys("Mod+"), None);
    }
}
