//! Which sign-in pages the window will open by itself. The engine hands the
//! address over, and Windows will start a program for some addresses, so only
//! `https` on the provider's own host is opened.

pub(super) const CODEX: &[&str] = &["auth.openai.com"];
pub(super) const CURSOR: &[&str] = &["www.cursor.com", "cursor.com"];
pub(super) const COMMAND_CODE: &[&str] = &["commandcode.ai"];
pub(super) const ANTIGRAVITY: &[&str] = &["accounts.google.com"];

pub(super) const REFUSED: &str =
    "The sign-in page was not opened: its address is not the provider's own.";

/// `https://`, one of `hosts` exactly, and nothing that could make a browser or
/// Windows read a different host from the one checked here.
pub(super) fn is_own(url: &str, hosts: &[&str]) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if url.chars().any(|c| c == '\\' || !c.is_ascii_graphic()) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    hosts.iter().any(|host| authority.eq_ignore_ascii_case(host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_providers_own_pages_open() {
        assert!(is_own("https://auth.openai.com/oauth/authorize?state=x", CODEX));
        assert!(is_own("https://www.cursor.com/loginDeepControl?uuid=x", CURSOR));
        assert!(is_own("https://commandcode.ai/studio/auth/cli?port=1", COMMAND_CODE));
    }

    #[test]
    fn nothing_else_opens() {
        for url in [
            "http://commandcode.ai/studio",
            "file:///C:/made-up.exe",
            "https://commandcode.ai.example.invalid/",
            "https://example.invalid/commandcode.ai",
            "https://commandcode.ai@example.invalid/",
            "https://example.invalid\\@commandcode.ai/",
            "https://commandcode.ai:8443/",
            "https://evil-commandcode.ai/",
            "https://commandcode.ai/a b",
            "https://",
            "",
        ] {
            assert!(!is_own(url, COMMAND_CODE), "{url:?}");
        }
        assert!(!is_own("https://commandcode.ai/", CODEX));
    }
}
