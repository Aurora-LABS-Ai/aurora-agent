//! What may leave the window, and that nothing opens an address any other way.

use std::fs;
use std::path::{Path, PathBuf};

use aurora_ui::{is_video, link_target, LinkTarget};

/// A made-up project, one for each test that asks.
fn project(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("aurora-link-{name}-{}", std::process::id()));
    fs::create_dir_all(root.join("src")).expect("folder");
    fs::write(root.join("src/main.rs"), "fn main() {}").expect("file");
    fs::write(root.join("My Notes.md"), "x").expect("file");
    root
}

#[test]
fn web_and_mail_addresses_open() {
    for href in [
        "https://example.com",
        "http://localhost:5273/agent-window",
        "https://example.com/a%20b?q=1&r=(2)#part",
        "mailto:someone@example.com",
        "mailto:someone@example.com?subject=A%20bug",
    ] {
        assert_eq!(link_target(href, None, None), LinkTarget::Web(href.into()), "{href}");
    }
}

#[test]
fn only_a_video_on_this_pc_is_played() {
    let root = project("video");
    for name in ["clip.mp4", "CLIP.WEBM", "clip.exe", "clip.mp4.exe", "clip.lnk"] {
        fs::write(root.join(name), "x").expect("file");
    }
    assert!(is_video(&root.join("clip.mp4")));
    assert!(is_video(&root.join("CLIP.WEBM")));
    for name in ["clip.exe", "clip.mp4.exe", "clip.lnk", "missing.mp4", "clip.exe:x.mp4", "clip.mp4 ", "src"] {
        assert!(!is_video(&root.join(name)), "{name}");
    }
    assert!(!is_video(Path::new("clip.mp4")));
    assert!(!is_video(Path::new(r"\\server\share\clip.mp4")));
}

#[test]
fn nasty_links_never_reach_windows() {
    let root = project("nasty");
    let nasty = [
        "file:///C:/Windows/System32/calc.exe",
        "file://server/share/x.exe",
        "FILE:///C:/x.bat",
        "File:x",
        "%66ile:///C:/x.bat",
        "file%3A%2F%2F%2FC%3A%2Fx.bat",
        r"\\server\share\x.exe",
        "//server/share/x.exe",
        r"\\?\C:\Windows\notepad.exe",
        "%5C%5Cserver%5Cshare%5Cx",
        r"\/server/share",
        "javascript:alert(1)",
        "JavaScript:alert(1)",
        "jav%61script:alert(1)",
        "data:text/html,<script>1</script>",
        "vbscript:x",
        "ms-msdt:/id",
        "ms-settings:windowsupdate",
        "search-ms:query=x",
        "calculator:",
        "shell:startup",
        "C:relative.exe",
        r"C:\Windows\System32\calc.exe",
        "../../outside.txt",
        "src/../../outside.txt",
        "%2e%2e/%2e%2e/outside.txt",
        "src/main.rs:stream",
        "CON",
        "src/nul.txt",
        "src/main.rs.",
        "src/.. /x",
        " https://example.com",
        "https://example.com ",
        "https://exa mple.com",
        "https://example.com/\"%20--flag",
        "https://example.com/\n",
        "ht\ttps://example.com",
        "HTTPS://example.com",
        "HtTp://example.com",
        "http:/example.com",
        "http:example.com",
        "https://",
        "https://user@evil.example",
        "https://ex%61mple.com",
        "https://example.com\u{202e}gpj.exe",
        r"https:\\example.com",
        "MAILTO:a@b.com",
        "mailto:a@b.com?attach=C:/secret",
        "mailto:a@b.com?%61ttach=x",
        "mailto://server",
        "%00",
        "a%0ab",
        "%ff",
    ];
    for href in nasty {
        let got = link_target(href, None, Some(&root));
        assert!(matches!(got, LinkTarget::Refused(_)), "{href:?} gave {got:?}");
    }
}

#[test]
fn a_file_in_the_project_is_named_for_the_editor() {
    let root = project("files");
    let main: PathBuf = root.join("src").join("main.rs").components().collect();
    for href in ["src/main.rs", "./src/main.rs", "src/main.rs:12", "src/main.rs:12:4", "src/main.rs#L3", "/src/main.rs"] {
        assert_eq!(link_target(href, None, Some(&root)), LinkTarget::File(main.clone()), "{href}");
    }
    let full = main.to_string_lossy().to_string();
    assert!(matches!(link_target(&full, None, Some(&root)), LinkTarget::File(_)));
    assert!(matches!(link_target("My%20Notes.md", None, Some(&root)), LinkTarget::File(_)));
    // From a document's own folder.
    assert!(matches!(
        link_target("main.rs", Some(&root.join("src")), Some(&root)),
        LinkTarget::File(_)
    ));
    assert!(matches!(link_target("src/none.rs", None, Some(&root)), LinkTarget::Refused(_)));
    assert!(matches!(link_target("src/main.rs", None, None), LinkTarget::Refused(_)));
    assert_eq!(link_target("#part", None, None), LinkTarget::Anchor);
}

/// The calls that hand something to Windows.
const OPENERS: &[&str] = &["open_url", "open_with_system", "ShellExecute", "Link::new("];

/// Fixed addresses and folders the app itself names. Nothing here comes from a
/// model, a tool, a file or a terminal.
const FIXED: &[&str] = &[
    "app/src/chat_actions.rs", // the chat's own saved folder
    "app/src/sidebar.rs",      // the project folder the person added
    "providers/src/account/signin.rs", // the provider's sign-in page
    "providers/src/account/plans.rs",  // the same page, https only
    "providers/src/parts.rs",  // a console address written in the code
    "providers/src/verda_card/detail.rs", // a console address written in the code
];

/// Still to move to `ui::open_link`, by their owners. Delete a line as it is done.
const TO_CHANGE: &[&str] = &[];

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn only_this_crate_hands_an_address_to_windows() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates");
    let root = crates.parent().expect("the repository");
    let mut all = Vec::new();
    let mut packages: Vec<PathBuf> = fs::read_dir(crates).expect("crates").flatten().map(|entry| entry.path()).collect();
    packages.push(root.join("app"));
    for package in packages {
        files(&package.join("src"), &mut all);
        files(&package.join("examples"), &mut all);
    }
    assert!(all.iter().any(|path| path.starts_with(root.join("app"))), "the window itself was not read");
    let mut wrong = Vec::new();
    for path in all {
        let name = path
            .strip_prefix(crates)
            .or_else(|_| path.strip_prefix(root))
            .expect("inside")
            .to_string_lossy()
            .replace('\\', "/");
        let name = name.as_str();
        if name == "ui/src/link.rs" || FIXED.contains(&name) || TO_CHANGE.contains(&name) {
            continue;
        }
        let text = fs::read_to_string(&path).expect("read");
        let code: String = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for opener in OPENERS {
            if code.contains(opener) {
                wrong.push(format!("{name}: {opener}"));
            }
        }
        // A text view without a handler opens any link by itself.
        let views = code.matches("TextView::new(").count() + code.matches("TextView::markdown(").count();
        if views > code.matches(".on_link_click(").count() {
            wrong.push(format!("{name}: a TextView without on_link_click"));
        }
    }
    assert!(wrong.is_empty(), "use ui::open_link:\n{}", wrong.join("\n"));
}
