//! Deleting a skill from disk (today's `deleteSkillFromDisk`). The folder
//! holding `SKILL.md` goes with everything in it; a loose `.md` skill goes as a
//! file. Only what lies strictly inside a skills folder: the project's
//! `.aurora/skills` or `.agents/skills`, or the person's own. The window's host
//! judges the path again before the engine gets it.

use aurora_ui as ui;
use gpui_kit::*;
use serde_json::{json, Value};

use super::Skill;
use crate::commands;
use crate::page::PluginsPage;

/// What will be removed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Target {
    pub path: String,
    /// The skill's whole folder, not one file.
    pub folder: bool,
}

const PROJECT_FOLDERS: [&str; 2] = [".aurora/skills", ".agents/skills"];

fn norm(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

fn inside(path: &str, root: &str) -> bool {
    let (path, root) = (norm(path), norm(root));
    !root.is_empty()
        && path
            .strip_prefix(&root)
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|rest| !rest.is_empty())
}

/// `None` when there is nothing on disk Aurora may remove for it.
pub(crate) fn target(skill: &Skill, project: Option<&str>, global: Option<&str>) -> Option<Target> {
    let roots: Vec<String> = match skill.source.as_str() {
        "workspace" => project
            .map(|root| {
                PROJECT_FOLDERS
                    .iter()
                    .map(|folder| format!("{}/{folder}", norm(root)))
                    .collect()
            })
            .unwrap_or_default(),
        "global" => global.map(str::to_string).into_iter().collect(),
        _ => return None,
    };
    let file = skill.file();
    let (parent, name) = file.rsplit_once(['/', '\\'])?;
    let folder = name.eq_ignore_ascii_case("skill.md");
    let path = if folder { parent } else { file };
    if norm(path).split('/').any(|step| step == ".." || step == ".") {
        return None;
    }
    roots.iter().any(|root| inside(path, root)).then(|| Target {
        path: path.to_string(),
        folder,
    })
}

impl PluginsPage {
    pub(crate) fn delete_target(&self, skill: &Skill) -> Option<Target> {
        target(
            skill,
            self.skills_root.as_deref(),
            self.skills.global_path.as_deref(),
        )
    }

    pub(crate) fn ask_delete(&mut self, skill: Skill, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doomed) = self.delete_target(&skill) else {
            return;
        };
        let inside = if doomed.folder { " and everything inside it" } else { "" };
        let message = format!(
            "Deletes {}{inside}. This can't be undone.",
            ui::path_words(&doomed.path)
        );
        let page = cx.entity();
        ui::confirm(
            window,
            cx,
            ui::Confirm {
                title: format!("Delete {}?", skill.name).into(),
                message: message.into(),
                action: "Delete".into(),
                destructive: true,
            },
            move |_, cx| {
                page.update(cx, |page, cx| {
                    page.delete_skill(skill.clone(), doomed.clone(), cx)
                });
            },
        );
    }

    fn delete_skill(&mut self, skill: Skill, doomed: Target, cx: &mut Context<Self>) {
        if self.skills.saving {
            return;
        }
        self.skills.saving = true;
        self.skills.notice = None;
        self.skills.removed = None;
        let host = self.host.clone();
        cx.spawn(async move |this, cx| {
            let deleted = commands::delete_path(host.clone(), doomed.path.clone()).await;
            // The switch outlives the files: left behind it would count against
            // the loadout in every project that had this skill equipped.
            let unequipped = match &deleted {
                Ok(()) => forget(host, &skill.storage_key).await,
                Err(_) => Ok(()),
            };
            // Fails only once the page is gone.
            let _ = this.update(cx, |this, cx| {
                this.skills.saving = false;
                match (deleted, unequipped) {
                    (Ok(()), Ok(())) => {
                        this.skills.removed = Some(format!(
                            "Deleted “{}”. Removed {} from disk.",
                            skill.name,
                            ui::path_words(&doomed.path)
                        ));
                    }
                    (Ok(()), Err(why)) => {
                        this.skills.notice = Some(format!(
                            "Deleted “{}”, but it is still marked as equipped: {why}",
                            skill.name
                        ));
                    }
                    (Err(why), _) => {
                        this.skills.notice =
                            Some(format!("Could not delete “{}”: {why}", skill.name));
                    }
                }
                this.load_skills(cx);
            });
        })
        .detach();
        cx.notify();
    }
}

/// Take the skill's switch out of every project, reading the switches fresh.
async fn forget(host: std::sync::Arc<dyn aurora_host::Host>, key: &str) -> Result<(), String> {
    let settings = commands::app_settings(host.clone()).await?;
    let mut toggles = settings["skillToggles"].as_object().cloned().unwrap_or_default();
    let mut found = false;
    for scope in toggles.values_mut() {
        if let Some(scope) = scope.as_object_mut() {
            found |= scope.remove(key).is_some();
        }
    }
    if !found {
        return Ok(());
    }
    commands::save_setting(host, "skillToggles", json!(Value::Object(toggles))).await
}

#[cfg(test)]
mod tests {
    // By name: `super::*` carries a `test` macro that recurses.
    use super::{target, Skill};

    fn skill(source: &str, path: &str) -> Skill {
        Skill {
            source: source.into(),
            path: path.into(),
            ..Skill::default()
        }
    }

    fn of(source: &str, path: &str) -> Option<(String, bool)> {
        target(
            &skill(source, path),
            Some("C:\\work\\piano-roll"),
            Some("C:\\made-up\\skills"),
        )
        .map(|t| (t.path, t.folder))
    }

    #[test]
    fn a_folder_skill_takes_its_folder_and_a_loose_one_its_file() {
        assert_eq!(
            of("workspace", "C:\\work\\piano-roll\\.aurora\\skills\\tidy\\SKILL.md"),
            Some(("C:\\work\\piano-roll\\.aurora\\skills\\tidy".into(), true))
        );
        assert_eq!(
            of("global", "C:/made-up/skills/quick.md"),
            Some(("C:/made-up/skills/quick.md".into(), false))
        );
    }

    #[test]
    fn nothing_outside_a_skills_folder_and_never_the_folder_itself() {
        for (source, path) in [
            ("workspace", "C:\\work\\piano-roll\\src\\index.md"),
            ("workspace", "C:/work/piano-roll/.aurora/skills/SKILL.md"),
            ("workspace", "C:/work/piano-roll/.aurora/skills/../../x/SKILL.md"),
            ("workspace", "C:/made-up/skills/write/SKILL.md"),
            ("global", "C:/work/piano-roll/.aurora/skills/tidy/SKILL.md"),
            ("global", "C:/made-up/skills/SKILL.md"),
            ("builtin", "C:/made-up/skills/write/SKILL.md"),
        ] {
            assert_eq!(of(source, path), None, "{source} {path}");
        }
        assert_eq!(
            target(&skill("workspace", "C:/a/.aurora/skills/x.md"), None, None),
            None
        );
    }
}
