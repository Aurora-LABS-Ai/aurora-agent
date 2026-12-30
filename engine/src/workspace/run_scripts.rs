//! What a project says it can run: the scripts in its own manifests.
//!
//! The New tab lists these so a person can start `pnpm run dev` or
//! `cargo run` in a Terminal tab with one click. Only the project's root
//! folder is read, and only files the project wrote for this purpose
//! (`package.json` scripts, `Cargo.toml`, a `Makefile`, …). Nothing is guessed
//! from file extensions alone, and nothing is run here.
//!
//! Every command is written the way the project's own tool spells it
//! (`pnpm run dev` when there is a `pnpm-lock.yaml`), so it runs as typed in
//! the shell the Terminal opens.

use std::path::Path;

use serde::Serialize;
use serde_json::Value as Json;

/// More than this from one file is a list nobody scans; the rest are left out.
const MAX_PER_SOURCE: usize = 60;

/// One thing the project can run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunScript {
    /// The script's own name: `dev`, `build`, `test`.
    pub name: String,
    /// The line typed into the terminal: `pnpm run dev`.
    pub command: String,
    /// The file it came from: `package.json`, `Cargo.toml`, `Makefile`.
    pub source: String,
    /// What the script does, when the file says (`vite --port 5273`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Every runnable script declared in `root`'s manifests, the usual ones
/// (`dev`, `start`, `build`, `test`) first within each file. A manifest that
/// does not parse is skipped and named in the log; the others still count.
pub fn scan(root: &Path) -> Result<Vec<RunScript>, String> {
    if !root.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    let mut out = Vec::new();
    for mut found in [
        node(root),
        deno(root),
        cargo(root),
        python(root),
        go(root),
        dotnet(root),
        jvm(root),
        dart(root),
        php(root),
        rails(root),
        make(root),
        just(root),
        taskfile(root),
        compose(root),
    ] {
        found.sort_by_key(|s| priority(&s.name));
        found.truncate(MAX_PER_SOURCE);
        out.extend(found);
    }
    Ok(out)
}

/// The names people reach for first sort first; the rest keep file order
/// (the sort is stable).
fn priority(name: &str) -> u8 {
    match name {
        "dev" | "start" | "serve" | "run" | "up" => 0,
        "watch" | "preview" => 1,
        "build" => 2,
        "test" | "check" => 3,
        "lint" | "format" | "fmt" | "typecheck" => 4,
        _ => 5,
    }
}

fn read(root: &Path, file: &str) -> Option<String> {
    std::fs::read_to_string(root.join(file)).ok()
}

fn first_existing<'a>(root: &Path, files: &[&'a str]) -> Option<&'a str> {
    files.iter().copied().find(|f| root.join(f).is_file())
}

fn warn_unreadable(file: &str, root: &Path, error: impl std::fmt::Display) {
    crate::logging::log_warn(
        "run_scripts",
        &format!("{file} in {} did not parse: {error}", root.display()),
    );
}

fn script(name: &str, command: String, source: &str, detail: Option<String>) -> RunScript {
    RunScript {
        name: name.to_string(),
        command,
        source: source.to_string(),
        detail: detail.filter(|d| !d.trim().is_empty()),
    }
}

/// `./tool` on Unix, `.\tool.bat` on Windows: a wrapper script checked into
/// the project (`gradlew`, `mvnw`).
fn wrapper(name: &str) -> String {
    if cfg!(windows) {
        format!(".\\{name}.bat")
    } else {
        format!("./{name}")
    }
}

// ---- JavaScript ------------------------------------------------------------

/// npm lifecycle hooks: run by the package manager itself, never by hand.
const LIFECYCLE: &[&str] = &[
    "preinstall",
    "install",
    "postinstall",
    "prepare",
    "prepublish",
    "prepublishOnly",
    "prepack",
    "postpack",
    "preversion",
    "version",
    "postversion",
    "dependencies",
];

/// Which package manager the project uses: its `packageManager` field, else
/// its lockfile, else npm.
fn node_runner(root: &Path, manifest: &Json) -> &'static str {
    if let Some(declared) = manifest.get("packageManager").and_then(Json::as_str) {
        for tool in ["pnpm", "yarn", "bun", "npm"] {
            if declared.starts_with(&format!("{tool}@")) {
                return tool;
            }
        }
    }
    if root.join("pnpm-lock.yaml").is_file() {
        "pnpm"
    } else if root.join("yarn.lock").is_file() {
        "yarn"
    } else if root.join("bun.lockb").is_file() || root.join("bun.lock").is_file() {
        "bun"
    } else {
        "npm"
    }
}

fn node(root: &Path) -> Vec<RunScript> {
    let Some(text) = read(root, "package.json") else {
        return Vec::new();
    };
    let manifest: Json = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            warn_unreadable("package.json", root, e);
            return Vec::new();
        }
    };
    let Some(scripts) = manifest.get("scripts").and_then(Json::as_object) else {
        return Vec::new();
    };
    let runner = node_runner(root, &manifest);
    let hook = |name: &str| {
        // `predev` runs before `dev` by itself; listing it invites a double run.
        ["pre", "post"].iter().any(|p| {
            name.strip_prefix(p)
                .is_some_and(|base| !base.is_empty() && scripts.contains_key(base))
        })
    };
    scripts
        .iter()
        .filter(|(name, _)| !LIFECYCLE.contains(&name.as_str()) && !hook(name))
        .map(|(name, body)| {
            script(
                name,
                format!("{runner} run {name}"),
                "package.json",
                body.as_str().map(str::to_string),
            )
        })
        .collect()
}

fn deno(root: &Path) -> Vec<RunScript> {
    let Some(file) = first_existing(root, &["deno.json", "deno.jsonc"]) else {
        return Vec::new();
    };
    let text = read(root, file).unwrap_or_default();
    let manifest: Json = match serde_json::from_str(&strip_line_comments(&text)) {
        Ok(v) => v,
        Err(e) => {
            warn_unreadable(file, root, e);
            return Vec::new();
        }
    };
    let Some(tasks) = manifest.get("tasks").and_then(Json::as_object) else {
        return Vec::new();
    };
    tasks
        .iter()
        .map(|(name, body)| {
            let detail = body
                .as_str()
                .or_else(|| body.get("command").and_then(Json::as_str))
                .map(str::to_string);
            script(name, format!("deno task {name}"), file, detail)
        })
        .collect()
}

/// `deno.jsonc` allows `//` comments; drop whole comment lines so it parses.
/// A comment after a value on the same line is left, and that file is skipped
/// as unparsable rather than guessed at.
fn strip_line_comments(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

// ---- Rust, Python, Go, .NET, JVM, Dart, PHP, Ruby ---------------------------

fn parse_toml(root: &Path, file: &str) -> Option<toml::Value> {
    let text = read(root, file)?;
    match text.parse::<toml::Value>() {
        Ok(v) => Some(v),
        Err(e) => {
            warn_unreadable(file, root, e);
            None
        }
    }
}

fn cargo(root: &Path) -> Vec<RunScript> {
    let Some(manifest) = parse_toml(root, "Cargo.toml") else {
        return Vec::new();
    };
    let package = manifest.get("package");
    let name = package
        .and_then(|p| p.get("name"))
        .and_then(toml::Value::as_str)
        .map(str::to_string);
    let has_bin = root.join("src").join("main.rs").is_file()
        || manifest.get("bin").and_then(toml::Value::as_array).is_some_and(|b| !b.is_empty());
    let mut out = Vec::new();
    if package.is_some() && has_bin {
        out.push(script("run", "cargo run".into(), "Cargo.toml", name.clone()));
    }
    if package.is_some() || manifest.get("workspace").is_some() {
        out.push(script("build", "cargo build".into(), "Cargo.toml", None));
        out.push(script("test", "cargo test".into(), "Cargo.toml", None));
    }
    out
}

fn table_keys(value: Option<&toml::Value>) -> Vec<(String, Option<String>)> {
    value
        .and_then(toml::Value::as_table)
        .map(|t| {
            t.iter()
                .map(|(k, v)| (k.clone(), v.as_str().map(str::to_string)))
                .collect()
        })
        .unwrap_or_default()
}

fn python(root: &Path) -> Vec<RunScript> {
    let mut out = Vec::new();
    if let Some(manifest) = parse_toml(root, "pyproject.toml") {
        let tool = manifest.get("tool");
        let uv = root.join("uv.lock").is_file();
        let poetry = tool.and_then(|t| t.get("poetry")).is_some();
        let pdm = tool.and_then(|t| t.get("pdm"));
        for (name, detail) in table_keys(pdm.and_then(|p| p.get("scripts"))) {
            out.push(script(&name, format!("pdm run {name}"), "pyproject.toml", detail));
        }
        // Entry points: runnable once installed, which `uv run` and
        // `poetry run` do for you. Without either there is no right spelling.
        let entry_points = table_keys(
            tool.and_then(|t| t.get("poetry"))
                .and_then(|p| p.get("scripts"))
                .or_else(|| manifest.get("project").and_then(|p| p.get("scripts"))),
        );
        let runner = if uv {
            Some("uv run")
        } else if poetry {
            Some("poetry run")
        } else {
            None
        };
        if let Some(runner) = runner {
            for (name, detail) in entry_points {
                out.push(script(&name, format!("{runner} {name}"), "pyproject.toml", detail));
            }
        }
    }
    if root.join("manage.py").is_file() {
        out.push(script(
            "runserver",
            "python manage.py runserver".into(),
            "manage.py",
            Some("Django development server".into()),
        ));
    }
    out
}

fn go(root: &Path) -> Vec<RunScript> {
    if !root.join("go.mod").is_file() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if root.join("main.go").is_file() {
        out.push(script("run", "go run .".into(), "go.mod", None));
    }
    out.push(script("build", "go build ./...".into(), "go.mod", None));
    out.push(script("test", "go test ./...".into(), "go.mod", None));
    out
}

fn files_with_extension(root: &Path, extensions: &[&str]) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| {
            Path::new(n)
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| extensions.iter().any(|want| x.eq_ignore_ascii_case(want)))
        })
        .collect();
    names.sort();
    names
}

fn dotnet(root: &Path) -> Vec<RunScript> {
    let projects = files_with_extension(root, &["csproj", "fsproj", "vbproj"]);
    let solutions = files_with_extension(root, &["sln", "slnx"]);
    let Some(source) = solutions.first().or(projects.first()).cloned() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if projects.len() == 1 {
        out.push(script("run", "dotnet run".into(), &projects[0], None));
    }
    out.push(script("build", "dotnet build".into(), &source, None));
    out.push(script("test", "dotnet test".into(), &source, None));
    out
}

fn jvm(root: &Path) -> Vec<RunScript> {
    if root.join("gradlew").is_file() || root.join("gradlew.bat").is_file() {
        let gradle = wrapper("gradlew");
        let source = first_existing(root, &["build.gradle.kts", "build.gradle"]).unwrap_or("gradlew");
        return vec![
            script("build", format!("{gradle} build"), source, None),
            script("test", format!("{gradle} test"), source, None),
        ];
    }
    if root.join("pom.xml").is_file() {
        let mvn = if root.join("mvnw").is_file() || root.join("mvnw.cmd").is_file() {
            if cfg!(windows) { ".\\mvnw.cmd".to_string() } else { "./mvnw".to_string() }
        } else {
            "mvn".to_string()
        };
        return vec![
            script("package", format!("{mvn} package"), "pom.xml", None),
            script("test", format!("{mvn} test"), "pom.xml", None),
        ];
    }
    Vec::new()
}

fn dart(root: &Path) -> Vec<RunScript> {
    let Some(text) = read(root, "pubspec.yaml") else {
        return Vec::new();
    };
    let manifest: serde_yaml::Value = match serde_yaml::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            warn_unreadable("pubspec.yaml", root, e);
            return Vec::new();
        }
    };
    let flutter = manifest
        .get("dependencies")
        .and_then(|d| d.get("flutter"))
        .is_some();
    let tool = if flutter { "flutter" } else { "dart" };
    vec![
        script("run", format!("{tool} run"), "pubspec.yaml", None),
        script("test", format!("{tool} test"), "pubspec.yaml", None),
    ]
}

fn php(root: &Path) -> Vec<RunScript> {
    let Some(text) = read(root, "composer.json") else {
        return Vec::new();
    };
    let manifest: Json = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            warn_unreadable("composer.json", root, e);
            return Vec::new();
        }
    };
    let Some(scripts) = manifest.get("scripts").and_then(Json::as_object) else {
        return Vec::new();
    };
    scripts
        .iter()
        // Composer's own event hooks (`post-install-cmd`, `pre-autoload-dump`).
        .filter(|(name, _)| !name.starts_with("pre-") && !name.starts_with("post-"))
        .map(|(name, body)| {
            let detail = match body {
                Json::String(s) => Some(s.clone()),
                Json::Array(a) => a.first().and_then(Json::as_str).map(str::to_string),
                _ => None,
            };
            script(name, format!("composer run {name}"), "composer.json", detail)
        })
        .collect()
}

fn rails(root: &Path) -> Vec<RunScript> {
    if !root.join("Gemfile").is_file() || !root.join("bin").join("rails").is_file() {
        return Vec::new();
    }
    let rails = if cfg!(windows) { "ruby bin/rails" } else { "bin/rails" };
    vec![
        script("server", format!("{rails} server"), "Gemfile", None),
        script("test", format!("{rails} test"), "Gemfile", None),
    ]
}

// ---- Task runners ----------------------------------------------------------

/// A target name a person would type: no pattern rules (`%.o`), no special
/// targets (`.PHONY`), no variables.
fn plain_target(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
}

fn make(root: &Path) -> Vec<RunScript> {
    let Some(file) = first_existing(root, &["Makefile", "makefile", "GNUmakefile"]) else {
        return Vec::new();
    };
    make_targets(&read(root, file).unwrap_or_default())
        .into_iter()
        .map(|name| script(&name, format!("make {name}"), file, None))
        .collect()
}

fn make_targets(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        // Recipe lines are indented; a rule starts at column 0.
        if line.starts_with(['\t', ' ', '#']) {
            continue;
        }
        let Some((head, rest)) = line.split_once(':') else {
            continue;
        };
        // `NAME := value` and `NAME ::= value` are variables.
        if rest.starts_with('=') || rest.starts_with(":=") || head.contains('=') {
            continue;
        }
        for name in head.split_whitespace() {
            if plain_target(name) && !out.iter().any(|n| n == name) {
                out.push(name.to_string());
            }
        }
    }
    out
}

fn just(root: &Path) -> Vec<RunScript> {
    let Some(file) = first_existing(root, &["justfile", "Justfile", ".justfile"]) else {
        return Vec::new();
    };
    just_recipes(&read(root, file).unwrap_or_default())
        .into_iter()
        .map(|name| script(&name, format!("just {name}"), file, None))
        .collect()
}

fn just_recipes(text: &str) -> Vec<String> {
    const KEYWORDS: &[&str] = &["set", "alias", "export", "import", "mod"];
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.starts_with(['\t', ' ', '#', '[']) {
            continue;
        }
        let Some((head, rest)) = line.split_once(':') else {
            continue;
        };
        if rest.starts_with('=') {
            continue;
        }
        let mut words = head.split_whitespace();
        let Some(first) = words.next() else {
            continue;
        };
        if KEYWORDS.contains(&first) {
            continue;
        }
        // `@name` runs quietly; `_name` is private by convention.
        let name = first.trim_start_matches('@');
        if name.starts_with('_') || !plain_target(name) {
            continue;
        }
        if !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
    }
    out
}

fn taskfile(root: &Path) -> Vec<RunScript> {
    let Some(file) = first_existing(root, &["Taskfile.yml", "Taskfile.yaml", "taskfile.yml", "taskfile.yaml"])
    else {
        return Vec::new();
    };
    let manifest: serde_yaml::Value = match serde_yaml::from_str(&read(root, file).unwrap_or_default()) {
        Ok(v) => v,
        Err(e) => {
            warn_unreadable(file, root, e);
            return Vec::new();
        }
    };
    let Some(tasks) = manifest.get("tasks").and_then(serde_yaml::Value::as_mapping) else {
        return Vec::new();
    };
    tasks
        .iter()
        .filter_map(|(name, body)| {
            let name = name.as_str()?;
            if body.get("internal").and_then(serde_yaml::Value::as_bool) == Some(true) {
                return None;
            }
            let detail = body
                .get("desc")
                .and_then(serde_yaml::Value::as_str)
                .map(str::to_string);
            Some(script(name, format!("task {name}"), file, detail))
        })
        .collect()
}

fn compose(root: &Path) -> Vec<RunScript> {
    let Some(file) = first_existing(
        root,
        &["compose.yaml", "compose.yml", "docker-compose.yml", "docker-compose.yaml"],
    ) else {
        return Vec::new();
    };
    vec![script("up", "docker compose up".into(), file, None)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, body) in files {
            let path = dir.path().join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, body).unwrap();
        }
        dir
    }

    fn commands(dir: &tempfile::TempDir) -> Vec<String> {
        scan(dir.path()).unwrap().into_iter().map(|s| s.command).collect()
    }

    #[test]
    fn package_json_scripts_use_the_projects_package_manager_and_skip_hooks() {
        let dir = project(&[
            (
                "package.json",
                r#"{"scripts":{"lint":"eslint .","build":"vite build","predev":"x","dev":"vite","postinstall":"y"}}"#,
            ),
            ("pnpm-lock.yaml", ""),
        ]);
        assert_eq!(
            commands(&dir),
            ["pnpm run dev", "pnpm run build", "pnpm run lint"],
            "usual names first, hooks left out"
        );
        let dev = &scan(dir.path()).unwrap()[0];
        assert_eq!(dev.detail.as_deref(), Some("vite"));
        assert_eq!(dev.source, "package.json");
    }

    #[test]
    fn the_package_manager_field_wins_over_lockfiles() {
        let dir = project(&[
            ("package.json", r#"{"packageManager":"yarn@4.1.0","scripts":{"start":"node ."}}"#),
            ("package-lock.json", "{}"),
        ]);
        assert_eq!(commands(&dir), ["yarn run start"]);
    }

    #[test]
    fn a_broken_manifest_is_skipped_and_the_rest_still_count() {
        let dir = project(&[
            ("package.json", "{ not json"),
            ("go.mod", "module x"),
            ("main.go", "package main"),
        ]);
        assert_eq!(commands(&dir), ["go run .", "go build ./...", "go test ./..."]);
    }

    #[test]
    fn cargo_runs_only_a_package_with_a_binary() {
        let lib = project(&[("Cargo.toml", "[package]\nname = \"lib\"\n")]);
        assert_eq!(commands(&lib), ["cargo build", "cargo test"]);
        let app = project(&[
            ("Cargo.toml", "[package]\nname = \"app\"\n"),
            ("src/main.rs", "fn main() {}"),
        ]);
        assert_eq!(commands(&app), ["cargo run", "cargo build", "cargo test"]);
    }

    #[test]
    fn python_entry_points_need_a_runner_that_installs_them() {
        let plain = project(&[("pyproject.toml", "[project.scripts]\nserve = \"app:main\"\n")]);
        assert!(commands(&plain).is_empty());
        let uv = project(&[
            ("pyproject.toml", "[project.scripts]\nserve = \"app:main\"\n"),
            ("uv.lock", ""),
            ("manage.py", ""),
        ]);
        assert_eq!(commands(&uv), ["uv run serve", "python manage.py runserver"]);
    }

    #[test]
    fn make_targets_skip_variables_patterns_and_special_targets() {
        let text = "CC := gcc\n.PHONY: build test\nbuild: deps\n\tgo build\n%.o: %.c\ntest:\n\tgo test\nX = 1\n";
        assert_eq!(make_targets(text), ["build", "test"]);
    }

    #[test]
    fn just_recipes_skip_settings_and_private_recipes() {
        let text = "set shell := [\"bash\"]\nversion := \"1\"\n@dev port=\"3000\":\n  run\n_helper:\n  x\nbuild: dev\n";
        assert_eq!(just_recipes(text), ["dev", "build"]);
    }

    #[test]
    fn a_folder_with_no_manifest_has_nothing_to_run() {
        let dir = project(&[("README.md", "# hi")]);
        assert!(scan(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn a_missing_folder_is_an_error_not_an_empty_list() {
        assert!(scan(Path::new("Z:/no/such/folder/anywhere")).is_err());
    }
}
