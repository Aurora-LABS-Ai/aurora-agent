//! Which folders are left out of the code index, what that removes, and what
//! ticking a box does (today's `code-index/folder-tree.ts`). A folder is named
//! relative to the project with forward slashes; case is ignored, as the engine
//! does on Windows.

use crate::commands::FolderCount;

#[derive(Debug)]
pub(crate) struct Node {
    pub path: String,
    pub name: String,
    pub files: u64,
    pub children: Vec<Node>,
}

/// The spelling a folder is stored and compared in.
pub(crate) fn key(path: &str) -> String {
    path.trim().replace('\\', "/").trim_matches('/').to_string()
}

fn fold(path: &str) -> String {
    key(path).to_lowercase()
}

fn same(a: &str, b: &str) -> bool {
    fold(a) == fold(b)
}

fn inside(path: &str, folder: &str) -> bool {
    fold(path).starts_with(&format!("{}/", fold(folder)))
}

fn sort(nodes: &mut [Node]) {
    nodes.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    for node in nodes {
        sort(&mut node.children);
    }
}

/// The folders as a tree, each level in name order. The engine sends parents
/// before children.
pub(crate) fn tree(folders: &[FolderCount]) -> Vec<Node> {
    let mut roots: Vec<Node> = Vec::new();
    for folder in folders {
        let path = key(&folder.path);
        let parts: Vec<&str> = path.split('/').collect();
        let Some((name, above)) = parts.split_last() else {
            continue;
        };
        let mut level = &mut roots;
        let mut walked = String::new();
        for part in above {
            if !walked.is_empty() {
                walked.push('/');
            }
            walked.push_str(part);
            // A missing parent leaves the folder at the level reached.
            let Some(at) = level.iter().position(|n| n.path == walked) else {
                break;
            };
            level = &mut level[at].children;
        }
        level.push(Node {
            name: name.to_string(),
            path: path.clone(),
            files: folder.files,
            children: Vec::new(),
        });
    }
    sort(&mut roots);
    roots
}

/// Left out itself or through a folder above it.
pub(crate) fn left_out(path: &str, excluded: &[String]) -> bool {
    excluded.iter().any(|f| same(path, f) || inside(path, f))
}

/// Left out only because a folder above it is.
pub(crate) fn left_out_by_parent(path: &str, excluded: &[String]) -> bool {
    excluded.iter().any(|f| inside(path, f))
}

/// Something below is left out.
pub(crate) fn has_left_out_child(path: &str, excluded: &[String]) -> bool {
    excluded.iter().any(|f| inside(f, path))
}

/// Files the left-out folders remove, each counted once.
pub(crate) fn left_out_files(folders: &[FolderCount], excluded: &[String]) -> u64 {
    folders
        .iter()
        .filter(|f| {
            excluded.iter().any(|out| same(&f.path, out)) && !left_out_by_parent(&f.path, excluded)
        })
        .map(|f| f.files)
        .sum()
}

/// Unticking adds the folder and drops those inside it; ticking removes it.
pub(crate) fn toggle(excluded: &[String], path: &str) -> Vec<String> {
    let path = key(path);
    if excluded.iter().any(|f| same(f, &path)) {
        return excluded.iter().filter(|f| !same(f, &path)).cloned().collect();
    }
    let mut next: Vec<String> = excluded
        .iter()
        .filter(|f| !inside(f, &path))
        .cloned()
        .collect();
    next.push(path);
    next
}

pub(crate) fn same_folders(a: &[String], b: &[String]) -> bool {
    let set = |list: &[String]| {
        list.iter()
            .map(|f| fold(f))
            .collect::<std::collections::BTreeSet<_>>()
    };
    set(a) == set(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders() -> Vec<FolderCount> {
        [
            ("converter", 381),
            ("converter/DawVert", 378),
            ("core", 43),
            ("core/song_edit", 7),
            ("converterx", 2),
            ("pyflp", 21),
        ]
        .map(|(path, files)| FolderCount {
            path: path.into(),
            files,
        })
        .into()
    }

    fn list(of: &[&str]) -> Vec<String> {
        of.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn builds_the_tree_in_name_order() {
        let tree = tree(&folders());
        assert_eq!(
            tree.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(),
            ["converter", "converterx", "core", "pyflp"]
        );
        assert_eq!(tree[0].children[0].path, "converter/DawVert");
    }

    #[test]
    fn counts_a_left_out_folder_once() {
        assert_eq!(left_out_files(&folders(), &list(&["converter"])), 381);
        assert_eq!(
            left_out_files(&folders(), &list(&["converter", "converter/DawVert"])),
            381
        );
        assert_eq!(
            left_out_files(&folders(), &list(&["converter/DawVert", "core/song_edit"])),
            385
        );
    }

    #[test]
    fn matches_the_folder_never_a_name_that_only_starts_the_same() {
        let out = list(&["converter"]);
        assert!(!left_out("converterx", &out));
        assert!(left_out("converter/DawVert", &out));
        assert!(!left_out_by_parent("converter", &out));
        assert!(left_out_by_parent("converter/DawVert", &out));
        assert!(has_left_out_child("core", &list(&["core/song_edit"])));
        assert!(!has_left_out_child("converter", &list(&["converterx"])));
    }

    #[test]
    fn reads_any_spelling() {
        assert!(left_out("converter", &list(&["Converter\\"])));
        assert!(same_folders(
            &list(&["/converter/", "core"]),
            &list(&["core", "Converter"])
        ));
    }

    #[test]
    fn unticking_a_parent_takes_over_its_children() {
        let out = toggle(&list(&["converter/DawVert", "core/song_edit"]), "converter");
        assert_eq!(out, list(&["core/song_edit", "converter"]));
        assert_eq!(toggle(&out, "converter"), list(&["core/song_edit"]));
    }
}
