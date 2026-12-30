//! What the model reads about a project: the project brief.
//!
//! Two shapes, decided by whether the project has any chats yet (Alvan's rule,
//! 2026-11-14):
//!
//! - **No chats:** the project's name, its stack and its folder tree. Nothing
//!   from git: there is no work of the person's to read yet, and git can carry
//!   things that must not leave the machine.
//! - **Chats:** the same, plus the person's own messages from the newest
//!   chats, open checklists, files the agent changed, how the agent's last
//!   reply ended, the project notes, failed background runs, and from git only
//!   the NAMES of uncommitted files with their line counts. Never diff
//!   contents, never commit messages.
//!
//! Pasted pictures are stored inside user text as base64 and are removed
//! completely. Every list is capped so a large repository cannot blow up the
//! brief. Measured on the planned shape (2026-11-14): 3,300 tokens for a small
//! project, 9,900 for Aurora's own (183 changed files, 13 chats).

use std::path::Path;

use serde_json::Value;

use crate::agent_runtime::session_store::SessionStore;
use crate::agent_runtime::types::{ContentBlock, ConversationMessage, MessageRole};

/// Chats read, newest first.
const CHAT_LIMIT: usize = 8;
/// The person's messages kept per chat (the newest ones).
const USER_MESSAGES_PER_CHAT: usize = 10;
/// Characters kept of one message.
const MESSAGE_CHARS: usize = 400;
/// Characters kept of the end of the agent's last reply.
const REPLY_TAIL_CHARS: usize = 600;
/// Files listed per chat as changed by the agent.
const CHANGED_FILES_PER_CHAT: usize = 15;
/// The whole chat section, newest chats first; older ones drop out past it.
const HISTORY_BUDGET_CHARS: usize = 24_000;
/// Folder-tree entries, and how deep it goes (0 = the project's own folder).
const TREE_LIMIT: usize = 250;
const TREE_MAX_DEPTH: usize = 2;
/// Uncommitted files listed.
const GIT_FILE_LIMIT: usize = 40;
/// Characters kept of each notes file.
const NOTES_CHARS: usize = 3_000;
const KNOWLEDGE_CHARS: usize = 8_000;

/// Folders that are build output, dependencies or tool state, never the
/// project's own structure.
const SKIP_DIRS: &[&str] = &[
    ".git", "node_modules", ".next", "dist", "build", "target", ".turbo", "out", "coverage",
    "__pycache__", ".venv", "venv", ".gradle", ".dart_tool", "Pods", ".idea", ".vs",
];
/// Hidden folders that ARE worth naming.
const VISIBLE_DOT_DIRS: &[&str] = &[".knowledge", ".github", ".claude"];

/// The tools whose calls change files.
const WRITE_TOOLS: &[&str] = &["file_write", "file_edit", "move_path", "delete_path"];

/// One chat, reduced to what says where the person is heading.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChatFacts {
    pub id: String,
    pub title: String,
    pub updated_at: String,
    /// `(done, total)` when the chat has a checklist.
    pub checklist: Option<(usize, usize)>,
    pub open_steps: Vec<String>,
    pub user_messages: Vec<String>,
    pub changed_files: Vec<String>,
    pub last_reply_tail: String,
}

/// Uncommitted work, by name only.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GitFacts {
    pub branch: String,
    /// `"M app/page.tsx +48 -14"`, at most [`GIT_FILE_LIMIT`].
    pub files: Vec<String>,
    pub total: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectFacts {
    pub name: String,
    pub stack: Vec<String>,
    pub tree: Vec<String>,
    pub tree_cut: bool,
    pub chats: Vec<ChatFacts>,
    pub git: Option<GitFacts>,
    /// `(file name, start of its text)`.
    pub notes: Vec<(String, String)>,
    pub failed_runs: Vec<String>,
}

impl ProjectFacts {
    /// Which shape of brief this is, for the log.
    pub fn shape(&self) -> &'static str {
        if self.chats.is_empty() {
            "tree-only"
        } else {
            "full"
        }
    }
}

/// Read everything the brief needs. Blocking: walks folders, reads files and
/// runs git, so call it from `spawn_blocking`.
pub fn gather(workspace: &Path, project_dir: &Path, store: &SessionStore) -> ProjectFacts {
    let mut facts = ProjectFacts {
        name: workspace
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| workspace.display().to_string()),
        stack: stack(workspace),
        ..ProjectFacts::default()
    };
    let (tree, cut) = tree(workspace);
    facts.tree = tree;
    facts.tree_cut = cut;
    facts.chats = chats(store);
    if facts.chats.is_empty() {
        return facts;
    }
    facts.git = git_facts(workspace);
    facts.notes = notes(workspace);
    facts.failed_runs = failed_runs(project_dir);
    facts
}

fn stack(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(raw) = std::fs::read_to_string(root.join("package.json")) {
        if let Ok(pkg) = serde_json::from_str::<Value>(&raw) {
            for section in ["dependencies", "devDependencies"] {
                let Some(deps) = pkg.get(section).and_then(Value::as_object) else { continue };
                for name in [
                    "next", "react", "vue", "svelte", "@angular/core", "electron", "@tauri-apps/api",
                    "tailwindcss", "typescript", "vite", "express",
                ] {
                    if let Some(version) = deps.get(name).and_then(Value::as_str) {
                        let entry = format!("{name} {version}");
                        if !out.contains(&entry) {
                            out.push(entry);
                        }
                    }
                }
            }
        }
    }
    for (file, label) in [
        ("Cargo.toml", "Rust (Cargo)"),
        ("src-tauri/Cargo.toml", "Tauri (Rust)"),
        ("pyproject.toml", "Python"),
        ("requirements.txt", "Python"),
        ("go.mod", "Go"),
        ("pubspec.yaml", "Dart/Flutter"),
        ("CMakeLists.txt", "C/C++ (CMake)"),
        ("pom.xml", "Java (Maven)"),
        ("build.gradle", "Gradle"),
        ("build.gradle.kts", "Gradle"),
    ] {
        if root.join(file).is_file() && !out.iter().any(|s| s == label) {
            out.push(label.to_string());
        }
    }
    out
}

/// Names only, folders first, three levels deep, at most [`TREE_LIMIT`]
/// entries. `(n)` after a folder is how many entries it holds.
fn tree(root: &Path) -> (Vec<String>, bool) {
    let mut out = Vec::new();
    let mut cut = false;
    walk(root, 0, &mut out, &mut cut);
    (out, cut)
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<String>, cut: &mut bool) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<(bool, String, std::path::PathBuf)> = read
        .filter_map(Result::ok)
        .map(|e| {
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            (is_dir, e.file_name().to_string_lossy().to_string(), e.path())
        })
        .filter(|(is_dir, name, _)| {
            if *is_dir && SKIP_DIRS.contains(&name.as_str()) {
                return false;
            }
            !name.starts_with('.') || VISIBLE_DOT_DIRS.contains(&name.as_str())
        })
        .collect();
    entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    let indent = "  ".repeat(depth);
    for (is_dir, name, path) in entries {
        if out.len() >= TREE_LIMIT {
            *cut = true;
            return;
        }
        if is_dir {
            let count = std::fs::read_dir(&path).map(|r| r.count()).unwrap_or(0);
            out.push(format!("{indent}{name}/ ({count})"));
            if depth < TREE_MAX_DEPTH {
                walk(&path, depth + 1, out, cut);
            }
        } else {
            out.push(format!("{indent}{name}"));
        }
    }
}

/// The newest chats that are not archived, reduced to [`ChatFacts`].
fn chats(store: &SessionStore) -> Vec<ChatFacts> {
    let Ok(mut summaries) = store.list_summaries() else { return Vec::new() };
    summaries.retain(|s| s.archived_at.is_none());
    summaries.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    summaries
        .into_iter()
        .take(CHAT_LIMIT)
        .filter_map(|summary| {
            let loaded = store.load(&summary.id).ok().flatten()?;
            let mut chat = read_chat(loaded.session.messages());
            chat.id = summary.id.clone();
            chat.title = summary.title.clone();
            chat.updated_at = summary.updated_at.clone();
            let (checklist, open) = checklist(&store.thread_dir(&summary.id).join("todos.json"));
            chat.checklist = checklist;
            chat.open_steps = open;
            Some(chat)
        })
        .collect()
}

/// Read one conversation: the person's words, the files the agent changed,
/// and how the agent's last reply ended.
pub fn read_chat(messages: &[ConversationMessage]) -> ChatFacts {
    let mut chat = ChatFacts::default();
    for message in messages {
        let text = message
            .blocks
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        let text = clean_text(&text);
        match message.role {
            MessageRole::User => {
                if !text.is_empty() {
                    chat.user_messages.push(cut_chars(&text, MESSAGE_CHARS));
                }
            }
            MessageRole::Assistant => {
                if !text.is_empty() {
                    chat.last_reply_tail = tail_chars(&text, REPLY_TAIL_CHARS);
                }
                for block in &message.blocks {
                    let ContentBlock::ToolUse { name, input, .. } = block else { continue };
                    if !WRITE_TOOLS.contains(&name.as_str()) {
                        continue;
                    }
                    for path in changed_paths(input) {
                        if !chat.changed_files.contains(&path) {
                            chat.changed_files.push(path);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let keep_from = chat.user_messages.len().saturating_sub(USER_MESSAGES_PER_CHAT);
    chat.user_messages.drain(..keep_from);
    chat
}

fn changed_paths(input: &Value) -> Vec<String> {
    if let Some(list) = input.get("affected_paths").and_then(Value::as_array) {
        let paths: Vec<String> = list.iter().filter_map(Value::as_str).map(str::to_string).collect();
        if !paths.is_empty() {
            return paths;
        }
    }
    ["path", "from", "source"]
        .iter()
        .filter_map(|key| input.get(*key).and_then(Value::as_str))
        .map(str::to_string)
        .take(1)
        .collect()
}

/// One line of words: pasted pictures removed entirely, the mid-turn
/// delivery note removed (the words after it are the person's), whitespace
/// folded.
pub fn clean_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<aurora_image") {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        rest = match after.find("</aurora_image>") {
            Some(end) => &after[end + "</aurora_image>".len()..],
            None => "",
        };
    }
    out.push_str(rest);
    let mut folded = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if folded.starts_with("[The user sent this") {
        if let Some(end) = folded.find(":]") {
            folded = folded[end + 2..].trim_start().to_string();
        }
    }
    folded
}

fn cut_chars(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let cut: String = text.chars().take(limit).collect();
    format!("{cut}…")
}

fn tail_chars(text: &str, limit: usize) -> String {
    let count = text.chars().count();
    if count <= limit {
        return text.to_string();
    }
    let tail: String = text.chars().skip(count - limit).collect();
    format!("…{tail}")
}

fn checklist(path: &Path) -> (Option<(usize, usize)>, Vec<String>) {
    let Ok(raw) = std::fs::read_to_string(path) else { return (None, Vec::new()) };
    let Ok(value) = serde_json::from_str::<Value>(&raw) else { return (None, Vec::new()) };
    let Some(items) = value.get("items").and_then(Value::as_array) else { return (None, Vec::new()) };
    if items.is_empty() {
        return (None, Vec::new());
    }
    let done = items
        .iter()
        .filter(|i| i.get("status").and_then(Value::as_str) == Some("completed"))
        .count();
    let open = items
        .iter()
        .filter(|i| i.get("status").and_then(Value::as_str) != Some("completed"))
        .filter_map(|i| i.get("content").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    (Some((done, items.len())), open)
}

/// Run git in the project with no console window. `None` when git is missing,
/// the folder is not a repository, or git fails.
fn run_git(root: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = std::process::Command::new("git");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd.arg("-C").arg(root).args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).to_string())
}

/// File names and line counts only. The status list is read as written:
/// trimming it eats the leading space of the first line and the first letter
/// of the path with it (" M AGENTS.md" became "GENTS.md" in the dry run).
fn git_facts(root: &Path) -> Option<GitFacts> {
    let status = run_git(root, &["status", "--porcelain=v1"])?;
    let counts: std::collections::HashMap<String, String> = run_git(root, &["diff", "HEAD", "--numstat"])
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let added = parts.next()?;
            let removed = parts.next()?;
            let path = parts.next()?;
            Some((path.to_string(), format!("+{added} -{removed}")))
        })
        .collect();
    let lines: Vec<&str> = status.lines().filter(|l| l.len() > 3).collect();
    let files = lines
        .iter()
        .take(GIT_FILE_LIMIT)
        .map(|line| {
            let code = line[..2].trim();
            let path = &line[3..];
            match counts.get(path) {
                Some(count) => format!("{code} {path} {count}"),
                None => format!("{code} {path}"),
            }
        })
        .collect();
    let branch = run_git(root, &["branch", "--show-current"]).unwrap_or_default().trim().to_string();
    Some(GitFacts { branch, files, total: lines.len() })
}

/// The folder tree exactly as the brief would list it, for the fingerprint.
pub(crate) fn tree_for_fingerprint(root: &Path) -> Vec<String> {
    tree(root).0
}

/// Uncommitted changes and the current commit, for the fingerprint. Never
/// sent: only hashed.
pub(crate) fn git_state_for_fingerprint(root: &Path) -> (Option<String>, Option<String>, Option<String>) {
    (
        run_git(root, &["rev-parse", "HEAD"]),
        run_git(root, &["status", "--porcelain=v1"]),
        run_git(root, &["diff", "HEAD", "--numstat"]),
    )
}

fn notes(root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (rel, limit) in [
        ("CLAUDE.md", NOTES_CHARS),
        ("AGENTS.md", NOTES_CHARS),
        (".knowledge/knowledge.md", KNOWLEDGE_CHARS),
    ] {
        if let Ok(text) = std::fs::read_to_string(root.join(rel)) {
            if !text.trim().is_empty() {
                out.push((rel.to_string(), cut_chars(&text, limit)));
            }
        }
    }
    out
}

/// Background runs that ended with an error, newest first, at most five.
fn failed_runs(project_dir: &Path) -> Vec<String> {
    let Ok(raw) = std::fs::read_to_string(project_dir.join("background-runs.json")) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&raw) else { return Vec::new() };
    let Some(runs) = value.get("runs").and_then(Value::as_array) else { return Vec::new() };
    let mut failed: Vec<(u64, String)> = runs
        .iter()
        .filter_map(|run| {
            let code = run.get("exitCode").and_then(Value::as_i64)?;
            if code == 0 {
                return None;
            }
            let command = run.get("command").and_then(Value::as_str).unwrap_or_default();
            let ended = run.get("endedAtMs").and_then(Value::as_u64).unwrap_or(0);
            Some((ended, format!("{} (exit {code})", cut_chars(command, 160))))
        })
        .collect();
    failed.sort_by(|a, b| b.0.cmp(&a.0));
    failed.into_iter().take(5).map(|(_, line)| line).collect()
}

/// The brief as the model reads it.
pub fn render(facts: &ProjectFacts) -> String {
    let mut parts: Vec<String> = Vec::new();
    let stack = if facts.stack.is_empty() { "unknown".to_string() } else { facts.stack.join(", ") };
    parts.push(format!("## Project\nname: {}\nstack: {stack}", facts.name));

    let mut tree = format!(
        "## Project tree (names only; (n) = entries inside)\n{}",
        if facts.tree.is_empty() { "(empty)".to_string() } else { facts.tree.join("\n") }
    );
    if facts.tree_cut {
        tree.push_str(&format!("\n(cut at {TREE_LIMIT} entries)"));
    }
    parts.push(tree);

    if facts.chats.is_empty() {
        parts.push("## Recent chats in this project\n(none yet: this project has no chats)".to_string());
        return parts.join("\n\n");
    }

    let mut used = 0usize;
    let mut entries = Vec::new();
    for chat in &facts.chats {
        let mut entry = format!(
            "- chat id {} \"{}\" (last active {} UTC)",
            chat.id,
            chat.title,
            chat.updated_at.get(..16).unwrap_or(&chat.updated_at).replace('T', " ")
        );
        if let Some((done, total)) = chat.checklist {
            entry.push_str(&format!("\n  checklist: {done} of {total} done"));
            if !chat.open_steps.is_empty() {
                entry.push_str(&format!("; open: {}", chat.open_steps.join("; ")));
            }
        }
        if !chat.user_messages.is_empty() {
            entry.push_str("\n  what the user asked, in order:");
            for message in &chat.user_messages {
                entry.push_str(&format!("\n    - {message}"));
            }
        }
        if !chat.changed_files.is_empty() {
            let shown: Vec<&str> = chat.changed_files.iter().take(CHANGED_FILES_PER_CHAT).map(String::as_str).collect();
            entry.push_str(&format!("\n  files the agent changed: {}", shown.join(", ")));
            if chat.changed_files.len() > CHANGED_FILES_PER_CHAT {
                entry.push_str(&format!(" (+{} more)", chat.changed_files.len() - CHANGED_FILES_PER_CHAT));
            }
        }
        if !chat.last_reply_tail.is_empty() {
            entry.push_str(&format!("\n  how the agent's last reply ended: {}", chat.last_reply_tail));
        }
        if !entries.is_empty() && used + entry.len() > HISTORY_BUDGET_CHARS {
            break;
        }
        used += entry.len();
        entries.push(entry);
    }
    parts.push(format!("## Recent chats in this project (newest first)\n{}", entries.join("\n")));

    if let Some(git) = &facts.git {
        let mut section = format!(
            "## Uncommitted files (names and line counts only)\nbranch: {}\ncount: {}",
            if git.branch.is_empty() { "(detached)" } else { &git.branch },
            git.total
        );
        if !git.files.is_empty() {
            section.push('\n');
            section.push_str(&git.files.join("\n"));
        }
        if git.total > git.files.len() {
            section.push_str(&format!("\n(+{} more)", git.total - git.files.len()));
        }
        parts.push(section);
    }

    if !facts.notes.is_empty() {
        let notes: Vec<String> = facts.notes.iter().map(|(name, text)| format!("### {name}\n{text}")).collect();
        parts.push(format!("## Project notes\n{}", notes.join("\n\n")));
    }

    if !facts.failed_runs.is_empty() {
        parts.push(format!("## Background runs that failed\n- {}", facts.failed_runs.join("\n- ")));
    }
    parts.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn user(text: &str) -> ConversationMessage {
        ConversationMessage::user_text(text, 0)
    }

    #[test]
    fn pasted_pictures_are_removed_entirely() {
        let text = "why they rendering like this?? <aurora_image media_type=\"image/jpeg\">/9j/4AAQSkZJRg</aurora_image> fix it";
        assert_eq!(clean_text(text), "why they rendering like this?? fix it");
        // A picture cut off by a size cap has no closing tag: drop to the end.
        assert_eq!(clean_text("see <aurora_image media_type=\"image/png\">iVBORw0K"), "see");
    }

    #[test]
    fn a_mid_turn_message_keeps_the_persons_words() {
        let text = "[The user sent this while your tool calls were running — results above may predate it:] wait a min";
        assert_eq!(clean_text(text), "wait a min");
    }

    #[test]
    fn a_chat_keeps_the_newest_ten_messages_and_the_changed_files() {
        let mut messages: Vec<ConversationMessage> = (1..=12).map(|i| user(&format!("message {i}"))).collect();
        let mut reply = ConversationMessage::user_text("", 0);
        reply.role = MessageRole::Assistant;
        reply.blocks = vec![
            ContentBlock::Text { text: "Done. Next I would add the tests.".into() },
            ContentBlock::ToolUse {
                id: "t1".into(),
                name: "file_edit".into(),
                input: json!({ "affected_paths": ["app/page.tsx", "lib/format.ts"] }),
            },
            ContentBlock::ToolUse {
                id: "t2".into(),
                name: "file_read".into(),
                input: json!({ "path": "README.md" }),
            },
        ];
        messages.push(reply);
        let chat = read_chat(&messages);
        assert_eq!(chat.user_messages.len(), 10);
        assert_eq!(chat.user_messages[0], "message 3");
        assert_eq!(chat.changed_files, vec!["app/page.tsx", "lib/format.ts"], "reads are not changes");
        assert_eq!(chat.last_reply_tail, "Done. Next I would add the tests.");
    }

    #[test]
    fn a_project_with_no_chats_sends_only_its_name_stack_and_tree() {
        let facts = ProjectFacts {
            name: "portal".into(),
            stack: vec!["next 16".into()],
            tree: vec!["app/ (2)".into(), "  page.tsx".into()],
            git: Some(GitFacts { branch: "main".into(), files: vec!["M secret.env".into()], total: 1 }),
            notes: vec![("CLAUDE.md".into(), "notes".into())],
            ..ProjectFacts::default()
        };
        assert_eq!(facts.shape(), "tree-only");
        let brief = render(&facts);
        assert!(brief.contains("page.tsx"));
        assert!(brief.contains("no chats"));
        assert!(!brief.contains("secret.env"), "no git without chats: {brief}");
        assert!(!brief.contains("CLAUDE.md"), "no notes without chats");
    }

    #[test]
    fn a_project_with_chats_names_changed_files_without_their_contents() {
        let facts = ProjectFacts {
            name: "portal".into(),
            chats: vec![ChatFacts {
                id: "c1".into(),
                title: "Redesign".into(),
                updated_at: "2026-11-13T10:25:58Z".into(),
                checklist: Some((1, 3)),
                open_steps: vec!["Verify on a phone".into()],
                user_messages: vec!["make it look professional".into()],
                ..ChatFacts::default()
            }],
            git: Some(GitFacts { branch: "master".into(), files: vec!["M app/page.tsx +48 -14".into()], total: 24 }),
            ..ProjectFacts::default()
        };
        let brief = render(&facts);
        assert!(brief.contains("chat id c1 \"Redesign\""));
        assert!(brief.contains("checklist: 1 of 3 done; open: Verify on a phone"));
        assert!(brief.contains("make it look professional"));
        assert!(brief.contains("M app/page.tsx +48 -14"));
        assert!(brief.contains("(+23 more)"));
    }

    #[test]
    fn the_tree_skips_dependencies_and_build_output() {
        let dir = std::env::temp_dir().join(format!("aurora-starter-tree-{}", uuid::Uuid::new_v4()));
        for sub in ["app", "node_modules/react", ".git", ".knowledge", "target/debug"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::write(dir.join("app/page.tsx"), "x").unwrap();
        std::fs::write(dir.join(".env"), "SECRET=1").unwrap();
        let (tree, cut) = tree(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!cut);
        assert_eq!(tree, vec![".knowledge/ (0)", "app/ (1)", "  page.tsx"]);
    }
}
