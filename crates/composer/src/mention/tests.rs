//! Today's ranking cases (`adapters/file-index.test.ts`), and the trigger.

use super::*;

const FILES: [&str; 8] = [
    "README.md",
    "src/apps/agent/components/composer/AgentComposer.tsx",
    "src/apps/agent/components/composer/ComposerMenu.tsx",
    "src/apps/agent/components/composer/ContextRing.tsx",
    "src/apps/agent/adapters/file-index.ts",
    "src/apps/ide/features/settings/QuickOpenModal.tsx",
    "src-tauri/src/explorer/file_list.rs",
    ".knowledge/lesson.md",
];

fn rels(files: &[&str], query: &str, limit: usize) -> Vec<String> {
    let index = Index::new(files.iter().map(|f| f.to_string()));
    let query = query.to_lowercase().replace('\\', "/");
    rank(&index.files, &query, limit).into_iter().map(|r| r.entry.rel).collect()
}

const COMPOSER: &str = "src/apps/agent/components/composer/AgentComposer.tsx";

#[test]
fn todays_ranking_cases() {
    assert_eq!(rels(&FILES, "Agent", 50)[0], COMPOSER);
    assert_eq!(rels(&FILES, "composer/Agent", 50)[0], COMPOSER);
    assert_eq!(rels(&FILES, "composer\\Agent", 50)[0], COMPOSER);
    assert!(rels(&FILES, "agcomp", 50).contains(&COMPOSER.to_string()));
    assert_eq!(rels(&FILES, "qom", 50)[0], "src/apps/ide/features/settings/QuickOpenModal.tsx");
    assert!(rels(&FILES, "composer", 3).iter().all(|f| f.contains("/composer/")));
    assert_eq!(rels(&FILES, "lesson", 50)[0], ".knowledge/lesson.md");
    assert_eq!(rels(&["a/file-index.test.ts", "b/file-index.ts"], "file-index.ts", 50), ["b/file-index.ts", "a/file-index.test.ts"]);
    let scattered = [COMPOSER, "example-themes/aurora-light-complete.json", "src/apps/agent/components/files/review.ts"];
    assert_eq!(rels(&scattered, "agcomp", 50), [COMPOSER]);
    assert!(rels(&FILES, "zzqx", 50).is_empty());
}

#[test]
fn a_bare_at_leads_with_the_chats_files_then_the_top_folders() {
    let index = Index::new(FILES.iter().map(|f| f.to_string()));
    let chat = [r"E:\proj\src\apps\agent\adapters\file-index.ts".to_string(), "gone.ts".to_string()];
    let found = groups(&index, "", &[], &chat, r"E:\proj");
    assert_eq!(found[0].label, "In this chat");
    assert_eq!(found[0].rows[0].entry.name(), "file-index.ts");
    assert_eq!(found[0].rows.len(), 1);
    let folders: Vec<&str> = found[1].rows.iter().map(|r| r.entry.rel.as_str()).collect();
    assert_eq!(folders, [".knowledge", "src", "src-tauri"]);
}

/// A bare `@` lists folders at the top, not the files beside them (today's
/// list). Every file is still found by its name, the top ones too.
#[test]
fn a_top_level_file_is_found_by_typing_its_name() {
    let index = Index::new([".aurora/style.md", "package.json", "src/a.ts"].map(String::from));
    let bare = groups(&index, "", &[], &[], "");
    assert_eq!(bare.len(), 1);
    assert_eq!(bare[0].label, "Project");
    for query in ["package.json", "pack", "json"] {
        let found = groups(&index, query, &[], &[], "");
        assert_eq!(found[0].label, "Files", "{query}");
        assert_eq!(found[0].rows[0].entry.rel, "package.json", "{query}");
    }
}

#[test]
fn open_files_lead_a_bare_at_and_are_not_listed_twice() {
    let index = Index::new(FILES.iter().map(|f| f.to_string()));
    let open = [r"E:\proj\README.md".to_string()];
    let chat = ["readme.md".to_string(), ".knowledge/lesson.md".to_string()];
    let mut found = groups(&index, "", &open, &chat, r"E:\proj");
    add_terminals(&mut found, "", &[OpenTerminal { id: "1".into(), title: "pwsh".into(), shell: "pwsh".into() }]);
    let said: Vec<(&str, Vec<&str>)> = found
        .iter()
        .take(3)
        .map(|g| (g.label, g.rows.iter().map(|r| r.entry.rel.as_str()).collect()))
        .collect();
    assert_eq!(
        said,
        [
            ("Open", vec!["README.md"]),
            ("In this chat", vec![".knowledge/lesson.md"]),
            ("Terminals", vec!["pwsh"]),
        ]
    );
}

#[test]
fn a_typed_query_lists_files_then_folders() {
    let index = Index::new(FILES.iter().map(|f| f.to_string()));
    let found = groups(&index, "explorer", &[], &[], "");
    let labels: Vec<_> = found.iter().map(|g| g.label).collect();
    assert_eq!(labels, ["Files", "Folders"]);
}

#[test]
fn the_picker_opens_only_on_an_at_that_starts_a_word() {
    assert_eq!(trigger("@", 1), Some((0, "")));
    assert_eq!(trigger("see @src/a", 10), Some((4, "src/a")));
    assert_eq!(trigger("mail a@b", 8), None);
    assert_eq!(trigger("see @a b", 8), None);
}

/// A big project's list must rank quickly. It runs off the drawing thread;
/// this only keeps it from becoming slow enough to lag behind typing.
#[test]
fn fifty_thousand_files_rank_well_inside_a_second() {
    let index = Index::new((0..50_000).map(|n| format!("src/module{}/part{n}/component_file_{n}.rs", n % 300)));
    let start = std::time::Instant::now();
    let found = groups(&index, "compfile4", &[], &[], "");
    let took = start.elapsed();
    println!("ranked 50,000 files in {took:?}");
    assert!(!found.is_empty());
    assert!(took.as_millis() < 1000, "{took:?}");
}

/// On a real project's list: `AURORA_FILE_LIST=<file, one path per line>`,
/// run with `-- --ignored --nocapture`.
#[test]
#[ignore = "needs a file list"]
fn a_real_projects_list_opens_quickly() {
    let path = std::env::var("AURORA_FILE_LIST").expect("AURORA_FILE_LIST");
    let text = std::fs::read_to_string(path).expect("the list");
    let start = std::time::Instant::now();
    let index = Index::new(text.lines().map(str::to_string));
    println!("{} files indexed in {:?}", text.lines().count(), start.elapsed());
    for query in ["", "c", "comp", "agentwin"] {
        let start = std::time::Instant::now();
        let found = groups(&index, query, &[], &[], "");
        let rows: usize = found.iter().map(|g| g.rows.len()).sum();
        println!("`{query}`: {rows} rows in {:?}", start.elapsed());
    }
}
