//! What deleting a skill may reach: one skill inside a skills folder (today's
//! `resolveSkillDeleteTarget`). This is a delete with no bin behind it, so the
//! path is judged again here, whatever the page asked.

/// The folders a project keeps its skills in.
const PROJECT_FOLDERS: [&str; 2] = ["/.aurora/skills/", "/.agents/skills/"];

/// Whether `path` lies strictly inside a skills folder: the person's own
/// (`global`) or a project's. A skills folder itself, a relative path and a
/// path with `..` in it do not.
pub fn is_one_skill(path: &str, global: Option<&str>) -> bool {
    let norm = |text: &str| text.replace('\\', "/").trim_end_matches('/').to_lowercase();
    let path = norm(path);
    let absolute = path.starts_with('/') || path.get(1..3) == Some(":/");
    if !absolute || path.split('/').any(|step| step == "." || step == "..") {
        return false;
    }
    let inside_global = global.map(norm).filter(|root| !root.is_empty()).is_some_and(|root| {
        path.strip_prefix(&root)
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|rest| !rest.is_empty())
    });
    inside_global
        || PROJECT_FOLDERS
            .iter()
            .any(|folder| path.split_once(folder).is_some_and(|(_, rest)| !rest.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GLOBAL: Option<&str> = Some("C:\\Users\\made\\.agent\\skills");

    #[test]
    fn a_skill_in_a_skills_folder_may_go() {
        for path in [
            "C:\\Users\\made\\.agent\\skills\\surface",
            "C:/Users/made/.agent/skills/loose.md",
            "E:/repo/.aurora/skills/review",
            "E:\\repo\\.agents\\skills\\quick.md",
            "/home/made/repo/.aurora/skills/review",
        ] {
            assert!(is_one_skill(path, GLOBAL), "{path}");
        }
    }

    #[test]
    fn nothing_else_may() {
        for path in [
            "E:/repo/src/index.ts",
            "E:/repo/.aurora/skills",
            "E:/repo/.aurora/skills/",
            "E:/repo/.aurora/skills/../../..",
            "E:/repo/.aurora/skills/review/../../../src",
            "C:\\Users\\made\\.agent\\skills",
            "C:\\Users\\made\\.agent\\skills-old\\x",
            "C:\\Users\\made",
            ".aurora/skills/review",
            "",
        ] {
            assert!(!is_one_skill(path, GLOBAL), "{path}");
        }
        assert!(!is_one_skill("C:/anywhere/x", Some("")), "an unknown global folder covers nothing");
    }
}
