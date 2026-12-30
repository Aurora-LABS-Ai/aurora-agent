//! The four stock starter rows under the home screen's message box
//! (`services/workspace/workspace-starter-prompts.ts` and
//! `workspace-summary.ts`). Rows written per project by a model are in
//! `written.rs`; these fill what it has not written.

use std::path::Path;

use aurora_ui as ui;

/// What a row is for; it picks the icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Architecture,
    Review,
    Plan,
    Tests,
    ReadFirst,
}

impl Kind {
    pub fn icon(self) -> ui::Name {
        match self {
            Kind::Architecture => ui::Name::WorkspaceTree,
            Kind::Review => ui::Name::Shield,
            Kind::Plan => ui::Name::FileEdit,
            Kind::Tests => ui::Name::Checklist,
            Kind::ReadFirst => ui::Name::BookOpen,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Starter {
    pub kind: Kind,
    pub title: String,
    /// What lands in the message box.
    pub prompt: String,
}

/// What a quick look at the project folder found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub name: String,
    pub framework: Option<&'static str>,
    pub has_git: bool,
    pub has_ts_config: bool,
    pub has_package_json: bool,
    /// The most common languages, at most four.
    pub languages: Vec<&'static str>,
}

const SKIPPED: [&str; 16] = [
    "node_modules", ".git", "dist", "build", ".next", ".nuxt", "target", "__pycache__", ".venv",
    "venv", ".idea", ".vscode", ".cursor", "coverage", ".turbo", ".cache",
];

fn language(file: &str) -> Option<&'static str> {
    let extension = file.rsplit('.').next()?.to_lowercase();
    Some(match extension.as_str() {
        "ts" | "tsx" => "TypeScript",
        "js" | "jsx" => "JavaScript",
        "py" => "Python",
        "rs" => "Rust",
        "go" => "Go",
        "java" => "Java",
        "rb" => "Ruby",
        "php" => "PHP",
        "cs" => "C#",
        "cpp" => "C++",
        "c" => "C",
        "swift" => "Swift",
        "kt" => "Kotlin",
        "vue" => "Vue",
        "svelte" => "Svelte",
        _ => return None,
    })
}

/// Look at the folder and the folders directly in it. `None` when it cannot be
/// read. Reads the disk: call off the window's thread.
pub fn scan(root: &Path) -> Option<Summary> {
    let mut summary = Summary {
        name: root
            .file_name()
            .map_or_else(|| "workspace".to_string(), |n| n.to_string_lossy().into_owned()),
        ..Summary::default()
    };
    let mut counts: Vec<(&'static str, usize)> = Vec::new();
    let mut count = |file: &str| {
        if let Some(found) = language(file) {
            match counts.iter_mut().find(|(name, _)| *name == found) {
                Some((_, n)) => *n += 1,
                None => counts.push((found, 1)),
            }
        }
    };
    for entry in std::fs::read_dir(root).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        match name.as_str() {
            ".git" => summary.has_git = true,
            "tsconfig.json" => summary.has_ts_config = true,
            "package.json" => summary.has_package_json = true,
            "next.config.js" | "next.config.mjs" | "next.config.ts" => {
                summary.framework = Some("Next.js")
            }
            "nuxt.config.ts" | "nuxt.config.js" => summary.framework = Some("Nuxt"),
            "vite.config.ts" | "vite.config.js" => {
                summary.framework.get_or_insert("Vite");
            }
            "Cargo.toml" => {
                summary.framework.get_or_insert("Rust (Cargo)");
            }
            "go.mod" => {
                summary.framework.get_or_insert("Go");
            }
            "requirements.txt" | "pyproject.toml" => {
                summary.framework.get_or_insert("Python");
            }
            "tauri.conf.json" => summary.framework = Some("Tauri"),
            _ => {}
        }
        if SKIPPED.contains(&name.as_str()) {
            continue;
        }
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            // A folder that cannot be read is left out of the count.
            for inside in std::fs::read_dir(entry.path()).into_iter().flatten().flatten() {
                if inside.file_type().is_ok_and(|kind| kind.is_file()) {
                    count(&inside.file_name().to_string_lossy());
                }
            }
        } else {
            count(&name);
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1));
    summary.languages = counts.into_iter().take(4).map(|(name, _)| name).collect();
    Some(summary)
}

fn join(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => one.to_string(),
        [one, two] => format!("{one} and {two}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

fn row(kind: Kind, title: impl Into<String>, prompt: impl Into<String>) -> Starter {
    Starter {
        kind,
        title: title.into(),
        prompt: prompt.into(),
    }
}

/// Always four rows in the same order, so a finished scan only rewords them.
pub fn starters(summary: Option<&Summary>) -> Vec<Starter> {
    let Some(found) = summary else {
        return vec![
            row(Kind::Architecture, "Explain how this codebase is organized", "Explain the architecture of this workspace, identify the main entry points, and summarize how the important pieces fit together."),
            row(Kind::Review, "Find likely bugs, risky areas, and missing validation", "Review this workspace for likely bugs, risky areas, and missing validation. Prioritize the highest-impact findings first."),
            row(Kind::Plan, "Plan the next high-impact improvement", "Propose the next high-impact improvement for this workspace, then outline the files and implementation steps involved."),
            row(Kind::Tests, "Identify the most important missing tests", "Identify the most important untested flows in this workspace and propose a focused test plan before writing tests."),
        ];
    };
    let name = &found.name;
    let architecture = match found.framework {
        Some("Tauri") => format!("Explain how the React frontend, Tauri commands, and Rust backend are connected in the {name} workspace. Map the main files and runtime data flow."),
        Some("Next.js") => format!("Explain the {name} workspace architecture with emphasis on routing, server/client boundaries, and the main data flow."),
        Some("Rust (Cargo)") => format!("Explain the {name} workspace structure, its main Rust modules, and how responsibilities are split across the codebase."),
        _ => format!("Explain the architecture of the {name} workspace, focusing on the main modules, data flow, and how the primary features are organized."),
    };
    let plan = if found.has_ts_config || found.has_package_json {
        format!("Propose the next high-impact improvement for the {name} workspace, then identify the frontend files and state/services that would need to change.")
    } else {
        format!("Propose the next high-impact improvement for the {name} workspace, then identify the files and modules that should change first.")
    };
    let review = if found.has_git {
        row(Kind::Review, format!("Review the current state of {name}"), format!("Review the {name} workspace like a code reviewer. Focus on behavioral risks, architectural debt, and the most important gaps to fix next."))
    } else {
        row(Kind::Review, format!("Review {name} for bugs and risky areas"), format!("Review the {name} workspace for likely bugs, regressions, and missing validation. Prioritize the highest-impact findings first."))
    };
    let third = if !found.languages.is_empty() && !found.has_package_json && !found.has_ts_config {
        let languages = join(&found.languages);
        row(Kind::ReadFirst, format!("Show me the core {languages} files to read first"), format!("The {name} workspace looks centered around {languages}. Identify the core files I should understand first and explain why they matter."))
    } else {
        row(Kind::Plan, format!("Plan the next high-impact improvement for {name}"), plan)
    };
    vec![
        row(Kind::Architecture, format!("Explain how {name} is organized"), architecture),
        review,
        third,
        row(Kind::Tests, format!("Identify the most important missing tests in {name}"), format!("Identify the most important untested flows in the {name} workspace and propose a focused test plan before writing tests.")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_rows_named_after_the_project_once_it_is_read() {
        let unread = starters(None);
        let read = starters(Some(&Summary {
            name: "lantern".into(),
            has_package_json: true,
            has_git: true,
            ..Summary::default()
        }));
        assert_eq!(unread.len(), 4);
        assert_eq!(read[0].title, "Explain how lantern is organized");
        assert_eq!(read[1].title, "Review the current state of lantern");
        assert!(read[2].prompt.contains("frontend files"));
        let kinds = |rows: &[Starter]| rows.iter().map(|r| r.kind).collect::<Vec<_>>();
        assert_eq!(kinds(&unread), kinds(&read));
    }

    #[test]
    fn a_project_without_a_manifest_is_told_what_to_read_first() {
        let rows = starters(Some(&Summary {
            name: "x".into(),
            languages: vec!["Rust", "C", "Go"],
            ..Summary::default()
        }));
        assert_eq!(rows[2].kind, Kind::ReadFirst);
        assert_eq!(rows[2].title, "Show me the core Rust, C, and Go files to read first");
    }

    #[test]
    fn a_folder_is_scanned_one_level_down() {
        let root = std::env::temp_dir().join(format!("aurora-starters-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("node_modules")).unwrap();
        std::fs::write(root.join("Cargo.toml"), "").unwrap();
        std::fs::write(root.join("src").join("main.rs"), "").unwrap();
        std::fs::write(root.join("node_modules").join("a.js"), "").unwrap();
        let found = scan(&root).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found.framework, Some("Rust (Cargo)"));
        assert_eq!(found.languages, ["Rust"]);
        assert!(!found.has_git);
        assert_eq!(scan(&root), None);
    }
}
