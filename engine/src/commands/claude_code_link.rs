//! Settings → Agent → Claude Code: finding Claude Code on this PC and
//! installing, switching and removing Aurora's mod for it, `aurora-link`.
//!
//! The mod (`resources/claude-code-plugin/`) gives Claude Code six tools over
//! the `aurora` command (send a task or continue a conversation, progress,
//! answer, stop, conversations, models) and wakes Claude when an Aurora task it
//! sent ends or asks something, by running `aurora events`. Everything here goes
//! through Claude Code's own command line (`claude plugin …`), so Claude Code
//! stays the owner of its settings: Aurora never edits `~/.claude` files itself.
//!
//! ## Why the files are compiled in
//!
//! The marketplace and the mod are a dozen small text files, each listed in
//! [`BUNDLE`]; a file the mod imports that is missing there breaks the installed
//! mod, which a test below guards. Carried in the binary
//! (`include_str!`) they are the same in a dev run and an installed build, and
//! the bundler's handling of `.claude-plugin` dot-folders never matters. On
//! install they are written to `<root>/claude-code-plugin/`, a folder that does
//! not move, because Claude Code remembers the marketplace by its path.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

/// The mod's name, and the marketplace it is listed in (`marketplace.json`).
const PLUGIN: &str = "aurora-link";
const MARKETPLACE: &str = "aurora";

/// The shipped files: (path inside the marketplace folder, contents).
const BUNDLE: &[(&str, &str)] = &[
    (
        ".claude-plugin/marketplace.json",
        include_str!("../../resources/claude-code-plugin/.claude-plugin/marketplace.json"),
    ),
    (
        "aurora-link/.claude-plugin/plugin.json",
        include_str!("../../resources/claude-code-plugin/aurora-link/.claude-plugin/plugin.json"),
    ),
    (
        "aurora-link/hooks/hooks.json",
        include_str!("../../resources/claude-code-plugin/aurora-link/hooks/hooks.json"),
    ),
    (
        "aurora-link/hooks/register.tsx",
        include_str!("../../resources/claude-code-plugin/aurora-link/hooks/register.tsx"),
    ),
    (
        "aurora-link/hooks/aurora-cli.ts",
        include_str!("../../resources/claude-code-plugin/aurora-link/hooks/aurora-cli.ts"),
    ),
    (
        "aurora-link/hooks/events.ts",
        include_str!("../../resources/claude-code-plugin/aurora-link/hooks/events.ts"),
    ),
    (
        "aurora-link/hooks/send.ts",
        include_str!("../../resources/claude-code-plugin/aurora-link/hooks/send.ts"),
    ),
    (
        "aurora-link/hooks/tasks.ts",
        include_str!("../../resources/claude-code-plugin/aurora-link/hooks/tasks.ts"),
    ),
    (
        "aurora-link/hooks/tools.ts",
        include_str!("../../resources/claude-code-plugin/aurora-link/hooks/tools.ts"),
    ),
    (
        "aurora-link/hooks/words.ts",
        include_str!("../../resources/claude-code-plugin/aurora-link/hooks/words.ts"),
    ),
    (
        "aurora-link/types/index.d.ts",
        include_str!("../../resources/claude-code-plugin/aurora-link/types/index.d.ts"),
    ),
    (
        "aurora-link/README.md",
        include_str!("../../resources/claude-code-plugin/aurora-link/README.md"),
    ),
];

/// The mod version this Aurora carries, read from its own `plugin.json`.
fn bundled_version() -> String {
    serde_json::from_str::<serde_json::Value>(BUNDLE[1].1)
        .ok()
        .and_then(|v| v.get("version").and_then(|s| s.as_str()).map(str::to_string))
        .unwrap_or_default()
}

/// Where the marketplace is written, and where Claude Code reads it from.
fn bundle_dir() -> PathBuf {
    crate::paths::claude_code_plugin_dir()
}

fn write_bundle(dir: &Path) -> Result<(), String> {
    for (rel, body) in BUNDLE {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
        }
        std::fs::write(&path, body).map_err(|e| format!("Could not write {}: {e}", path.display()))?;
    }
    Ok(())
}

// ── Finding and running Claude Code ──────────────────────────────────────────

/// `claude` on this PC: PATH first, then the installer's and npm's usual homes.
fn find_claude() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["claude.exe", "claude.cmd"]
    } else {
        &["claude"]
    };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".claude").join("local"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("npm"));
    }
    dirs.iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

struct Ran {
    ok: bool,
    stdout: String,
    stderr: String,
}

/// Run `claude <args>` with no console window. A `.cmd` (npm) goes through
/// `cmd /C`, which is the only way Windows starts one.
fn run_claude(claude: &Path, args: &[&str]) -> Result<Ran, String> {
    let is_cmd = claude
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd"));
    let mut command = if is_cmd {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(claude).args(args);
        c
    } else {
        let mut c = Command::new(claude);
        c.args(args);
        c
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.stdin(std::process::Stdio::null());
    let out = command
        .output()
        .map_err(|e| format!("Could not run Claude Code ({}): {e}", claude.display()))?;
    Ok(Ran {
        ok: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

/// The last JSON object on stdout (`--json` prints the result last), or none.
fn last_json(text: &str) -> Option<serde_json::Value> {
    text.lines()
        .rev()
        .find_map(|l| serde_json::from_str::<serde_json::Value>(l.trim()).ok())
}

/// A failed `claude` call as one sentence, with Claude Code's own words.
fn failure(what: &str, ran: &Ran) -> String {
    let said = last_json(&ran.stdout)
        .and_then(|v| {
            ["error", "message"]
                .iter()
                .find_map(|k| v.get(*k).and_then(|m| m.as_str()).map(str::to_string))
        })
        .unwrap_or_else(|| {
            let text = if ran.stderr.trim().is_empty() { &ran.stdout } else { &ran.stderr };
            text.trim().lines().last().unwrap_or("no message").to_string()
        });
    format!("Claude Code could not {what}: {said}")
}

// ── Status ───────────────────────────────────────────────────────────────────

/// What the card shows.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeLinkStatus {
    pub claude_found: bool,
    pub claude_version: Option<String>,
    /// The installed mod's id (`aurora-link@aurora`), when it is installed
    /// under any marketplace.
    pub plugin_id: Option<String>,
    pub plugin_installed: bool,
    pub plugin_enabled: bool,
    pub plugin_version: Option<String>,
    /// The version this Aurora carries; newer than the installed one means
    /// the card offers Update.
    pub bundled_version: String,
    pub update_available: bool,
    /// Session-only copies (`~/.claude/dev-mods/<session>/aurora-link`) a
    /// Claude session wrote while the mod was being built. They load only in
    /// that session, beside an installed one.
    pub dev_copies: usize,
    /// Why the plugin list could not be read, when Claude Code is there.
    pub error: Option<String>,
}

/// The mod's row in `claude plugin list --json`, under any marketplace.
fn find_plugin(list: &serde_json::Value) -> Option<(String, bool, Option<String>)> {
    list.as_array()?.iter().find_map(|p| {
        let id = p.get("id")?.as_str()?;
        (id == PLUGIN || id.starts_with(&format!("{PLUGIN}@"))).then(|| {
            (
                id.to_string(),
                p.get("enabled").and_then(|e| e.as_bool()).unwrap_or(false),
                p.get("version").and_then(|v| v.as_str()).map(str::to_string),
            )
        })
    })
}

/// `0.1.10` > `0.1.9`, numerically per part; anything unreadable is older.
fn is_newer(bundled: &str, installed: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> {
        v.split(|c: char| c == '.' || c == '-')
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .take(3)
            .collect()
    };
    parts(bundled) > parts(installed)
}

fn count_dev_copies() -> usize {
    let Some(home) = dirs::home_dir() else { return 0 };
    let Ok(sessions) = std::fs::read_dir(home.join(".claude").join("dev-mods")) else {
        return 0;
    };
    sessions
        .flatten()
        .filter(|s| s.path().join(PLUGIN).join(".claude-plugin").join("plugin.json").is_file())
        .count()
}

fn read_status() -> ClaudeLinkStatus {
    status_of(find_claude())
}

/// The status as the Claude Code program at `claude` tells it.
fn status_of(claude: Option<PathBuf>) -> ClaudeLinkStatus {
    let mut status = ClaudeLinkStatus {
        bundled_version: bundled_version(),
        dev_copies: count_dev_copies(),
        ..Default::default()
    };
    let Some(claude) = claude else { return status };
    status.claude_found = true;
    if let Ok(ran) = run_claude(&claude, &["--version"]) {
        status.claude_version = ran
            .stdout
            .split_whitespace()
            .next()
            .map(str::to_string)
            .filter(|v| !v.is_empty());
    }
    match run_claude(&claude, &["plugin", "list", "--json"]) {
        Ok(ran) if ran.ok => {
            let list: serde_json::Value = serde_json::from_str(ran.stdout.trim()).unwrap_or_default();
            if let Some((id, enabled, version)) = find_plugin(&list) {
                status.plugin_installed = true;
                status.plugin_enabled = enabled;
                status.update_available = version
                    .as_deref()
                    .is_some_and(|v| is_newer(&status.bundled_version, v));
                status.plugin_id = Some(id);
                status.plugin_version = version;
            }
        }
        Ok(ran) => status.error = Some(failure("list its plugins", &ran)),
        Err(e) => status.error = Some(e),
    }
    status
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| format!("The Claude Code task stopped: {e}"))?
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn claude_link_status() -> Result<ClaudeLinkStatus, String> {
    blocking(|| Ok(read_status())).await
}

/// Install the mod, or bring an installed one up to the version this Aurora
/// carries. Its `auroraPath` setting is this exe, so the mod runs the same
/// Aurora that installed it.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn claude_link_install() -> Result<ClaudeLinkStatus, String> {
    blocking(|| {
        let exe = std::env::current_exe()
            .map_err(|e| format!("Could not find Aurora's own program: {e}"))?;
        install(find_claude(), &bundle_dir(), &exe)
    })
    .await
}

/// As [`claude_link_install`], for a window that is not itself the program the
/// mod should run: `exe` answers the `aurora` command.
#[cfg(not(feature = "desktop"))]
pub async fn claude_link_install_for(exe: PathBuf) -> Result<ClaudeLinkStatus, String> {
    blocking(move || install(find_claude(), &bundle_dir(), &exe)).await
}

/// Write the mod into `dir` and have the Claude Code at `claude` install it,
/// or update the installed one, to run `exe`.
fn install(claude: Option<PathBuf>, dir: &Path, exe: &Path) -> Result<ClaudeLinkStatus, String> {
    let claude = claude.ok_or("Claude Code is not installed on this PC.")?;
    write_bundle(dir)?;
    let dir_text = dir.to_string_lossy().into_owned();
    let config = format!("auroraPath={}", exe.to_string_lossy());

    let before = status_of(Some(claude.clone()));
    if before.plugin_installed {
        // The marketplace is the folder just rewritten; refresh it, then update.
        let _ = run_claude(&claude, &["plugin", "marketplace", "update", MARKETPLACE]);
        let id = before.plugin_id.clone().unwrap_or_else(|| format!("{PLUGIN}@{MARKETPLACE}"));
        let ran = run_claude(&claude, &["plugin", "update", &id])?;
        if !ran.ok {
            return Err(failure("update aurora-link", &ran));
        }
    } else {
        let ran = run_claude(
            &claude,
            &[
                "plugin", "install", PLUGIN, "--marketplace", &dir_text, "--scope", "user",
                "--config", &config, "--json", "-y",
            ],
        )?;
        if !ran.ok {
            return Err(failure("install aurora-link", &ran));
        }
    }
    crate::logging::log_info("claude_link", &format!("installed or updated from {dir_text}"));
    Ok(status_of(Some(claude)))
}

/// Turn the installed mod on or off without removing it.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn claude_link_set_enabled(enabled: bool) -> Result<ClaudeLinkStatus, String> {
    blocking(move || {
        let claude = find_claude().ok_or("Claude Code is not installed on this PC.")?;
        let id = read_status().plugin_id.ok_or("aurora-link is not installed.")?;
        let verb = if enabled { "enable" } else { "disable" };
        let ran = run_claude(&claude, &["plugin", verb, &id])?;
        if !ran.ok {
            return Err(failure(&format!("{verb} aurora-link"), &ran));
        }
        Ok(read_status())
    })
    .await
}

/// Remove the mod from Claude Code. The marketplace entry stays, so a later
/// Install is one command again.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn claude_link_uninstall() -> Result<ClaudeLinkStatus, String> {
    blocking(|| {
        let claude = find_claude().ok_or("Claude Code is not installed on this PC.")?;
        let id = read_status().plugin_id.ok_or("aurora-link is not installed.")?;
        let ran = run_claude(&claude, &["plugin", "uninstall", &id, "--json", "-y"])?;
        if !ran.ok {
            return Err(failure("remove aurora-link", &ran));
        }
        Ok(read_status())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mod_is_found_under_any_marketplace() {
        let list = serde_json::json!([
            {"id": "cloudflare@claude-plugins-official", "enabled": true, "version": "1.0.4"},
            {"id": "aurora-link@aurora", "enabled": false, "version": "0.1.0"}
        ]);
        assert_eq!(
            find_plugin(&list),
            Some(("aurora-link@aurora".to_string(), false, Some("0.1.0".to_string())))
        );
        assert_eq!(find_plugin(&serde_json::json!([{"id": "aurora-linker@x"}])), None);
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "1.0.0"));
    }

    #[test]
    fn the_bundle_carries_a_readable_version_and_every_file() {
        assert_eq!(bundled_version(), "0.2.1");
        let dir = tempfile::tempdir().unwrap();
        write_bundle(dir.path()).unwrap();
        for (rel, _) in BUNDLE {
            assert!(dir.path().join(rel).is_file(), "{rel} was not written");
        }
    }

    /// Every file of the mod in the repo, as paths inside the marketplace
    /// folder, tests left out (they are not shipped).
    fn repo_files(dir: &Path, root: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                repo_files(&path, root, out);
                continue;
            }
            let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            if !rel.contains(".test.") {
                out.push(rel);
            }
        }
    }

    #[test]
    fn every_file_of_the_mod_is_shipped() {
        // The mod's files import each other; one left out of BUNDLE installs
        // a mod that does not load.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/claude-code-plugin");
        let mut in_repo = Vec::new();
        repo_files(&root, &root, &mut in_repo);
        in_repo.sort();
        let mut shipped: Vec<String> = BUNDLE.iter().map(|(rel, _)| rel.to_string()).collect();
        shipped.sort();
        assert_eq!(shipped, in_repo);
    }

    /// A made-up Claude Code: it lists no plugins and writes down what it is
    /// asked, so nothing on this PC is touched.
    #[cfg(windows)]
    #[test]
    fn install_asks_claude_to_run_the_program_it_is_given() {
        let dir = tempfile::tempdir().unwrap();
        let claude = dir.path().join("claude.cmd");
        let asked = dir.path().join("asked.txt");
        std::fs::write(
            &claude,
            "@echo off\r\necho %*>>\"%~dp0asked.txt\"\r\nif \"%2\"==\"list\" echo []\r\n",
        )
        .unwrap();
        let exe = dir.path().join("made up").join("aurora.exe");
        let bundle = dir.path().join("bundle");

        install(Some(claude), &bundle, &exe).expect("installs");

        let asked = std::fs::read_to_string(asked).unwrap();
        let install = asked.lines().find(|line| line.starts_with("plugin install")).expect("install");
        assert!(install.contains(&format!("auroraPath={}", exe.to_string_lossy())), "{install}");
        assert!(bundle.join(".claude-plugin/marketplace.json").is_file());
    }

    #[test]
    fn install_without_claude_code_says_so_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("bundle");
        let refused = install(None, &bundle, Path::new("aurora.exe"));
        assert_eq!(refused.unwrap_err(), "Claude Code is not installed on this PC.");
        assert!(!bundle.exists());
    }

    /// Reads (never changes) the real Claude Code on this PC.
    /// `cargo test --lib live_claude_link_status -- --ignored --nocapture`
    #[test]
    #[ignore = "reads this PC's Claude Code"]
    fn live_claude_link_status() {
        let status = read_status();
        println!("{status:#?}");
        assert!(status.claude_found, "claude was not found");
        assert!(status.error.is_none(), "{:?}", status.error);
    }

    #[test]
    fn a_json_error_is_quoted_from_claude_code() {
        let ran = Ran {
            ok: false,
            stdout: "noise\n{\"error\":\"marketplace not found\"}\n".into(),
            stderr: String::new(),
        };
        assert_eq!(
            failure("install aurora-link", &ran),
            "Claude Code could not install aurora-link: marketplace not found"
        );
    }
}
