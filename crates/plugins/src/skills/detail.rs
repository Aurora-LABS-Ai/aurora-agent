//! The chosen skill: what it is for, what triggers it, where it lives, and the
//! playbook itself, drawn as the document it is.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::base::text::TextView;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{playbook, Skill, SkillsState};
use crate::commands;
use crate::page::{PluginsPage, Sheet};
use crate::parts;

impl SkillsState {
    /// The skill on the right: the chosen one, else the first equipped, else
    /// the first.
    pub fn current(&self, root: Option<&str>) -> Option<&Skill> {
        self.open
            .as_deref()
            .and_then(|key| self.list.iter().find(|s| s.storage_key == key))
            .or_else(|| self.list.iter().find(|s| self.equipped_saved(root, &s.storage_key)))
            .or_else(|| self.list.first())
    }
}

impl PluginsPage {
    pub(crate) fn open_skill(&mut self, key: &str, cx: &mut Context<Self>) {
        self.skills.open = Some(key.to_string());
        cx.notify();
    }

    /// Read the chosen skill's file, once.
    fn read_playbook(&mut self, skill: &Skill, cx: &mut Context<Self>) {
        let key = skill.storage_key.clone();
        if self.skills.body.as_ref().is_some_and(|(of, _)| *of == key) {
            return;
        }
        self.skills.body = Some((key.clone(), None));
        let (host, path) = (self.host.clone(), skill.file().to_string());
        cx.spawn(async move |this, cx| {
            let read = commands::read_file(host, path).await;
            // Fails only once the page is gone.
            let _ = this.update(cx, |this, cx| {
                if let Some((of, body)) = &mut this.skills.body {
                    if *of == key {
                        *body = Some(match read {
                            Ok(file) => Ok(playbook(&file).to_string().into()),
                            Err(error) => Err(format!("Could not read this skill's file: {error}")),
                        });
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn skill_sheet(&mut self, window: &Window, cx: &mut Context<Self>) -> Sheet {
        let mut main = Vec::new();
        for problem in [&self.skills.error, &self.skills.notice].into_iter().flatten() {
            main.push(ui::inline_error(problem.clone(), cx).into_any_element());
        }
        if let Some(removed) = &self.skills.removed {
            main.push(parts::note(removed.clone(), cx).into_any_element());
        }
        let current = self.skills.current(self.skills_root.as_deref()).cloned();
        let Some(skill) = current else {
            if self.skills.loaded {
                main.push(
                    ui::card(cx)
                        .child(ui::empty_state(
                            "No skills yet",
                            self.skill_folders(),
                            None,
                            cx,
                        ))
                        .into_any_element(),
                );
            }
            return Sheet {
                title: "Skills".into(),
                words: "Playbooks the agent can load for a task.".into(),
                controls: None,
                main,
                side: Vec::new(),
                width: theme::COLUMN_WIDTH,
            };
        };
        self.read_playbook(&skill, cx);
        main.push(Self::about(&skill, cx));
        main.push(match self.skills.body.as_ref().and_then(|(_, body)| body.as_ref()) {
            None => parts::note("Reading the playbook…", cx).into_any_element(),
            Some(Err(error)) => ui::inline_error(error.clone(), cx).into_any_element(),
            Some(Ok(text)) => {
                let style = ui::reply_style(text.starts_with('#'), window, cx);
                let id = SharedString::from(format!("playbook:{}", skill.storage_key));
                div()
                    .id("skill-body")
                    .w_full()
                    .min_w_0()
                    .text_role(Role::Reply, cx)
                    .child(
                        TextView::markdown(id, text.clone())
                            .style(style)
                            .selectable(true)
                            .on_link_click(|href, _, window, cx| ui::open_link(href, window, cx))
                            .link_tooltip(ui::link_hint),
                    )
                    .into_any_element()
            }
        });

        let (equipped, locked) = self.equip_state(&skill);
        let page = cx.entity();
        let key = skill.storage_key.clone();
        let doomed = skill.clone();
        let size = theme::get(cx).control.md;
        // Only what lies in a skills folder can be deleted from here.
        let delete = self.delete_target(&skill).is_some().then(|| {
            ui::icon_button("delete-skill", ui::Name::Trash, "Delete from disk", size, cx)
                .disabled(self.skills.saving)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.ask_delete(doomed.clone(), window, cx)
                }))
        });
        let controls = parts::controls(cx).children(delete).child(
            ui::switch("equip-open", equipped, format!("Equip {}", skill.name))
                .disabled(locked)
                .on_change(move |on, _, cx| {
                    page.update(cx, |page, cx| page.equip(key.clone(), on, cx));
                }),
        );
        Sheet {
            title: skill.name.clone().into(),
            words: format!(
                "{} skill · {}",
                skill.source_label(),
                if equipped { "Equipped" } else { "Not equipped" }
            ),
            controls: Some(controls.into_any_element()),
            main,
            side: Vec::new(),
            width: theme::COLUMN_WIDTH,
        }
    }

    /// What the skill is for, a step larger than its text, then the small print:
    /// what loads it and where it lies.
    fn about(skill: &Skill, cx: &App) -> AnyElement {
        let t = theme::get(cx);
        let mut facts = Vec::new();
        if !skill.triggers.is_empty() {
            facts.push(("Loaded when you write", skill.triggers.join(", ")));
        }
        facts.push(("File", ui::path_words(skill.file())));
        let facts = facts.into_iter().map(|(name, words)| {
            div()
                .flex()
                .gap(t.space.s2)
                .text_role(Role::Help, cx)
                .child(div().flex_none().text_color(t.color.text_subtle).child(name))
                .child(div().flex_1().min_w_0().text_color(t.color.text_muted).child(words))
        });
        div()
            .flex()
            .flex_col()
            .gap(t.space.s4)
            .pb(t.space.s5)
            .border_b(theme::stroke::HAIRLINE)
            .border_color(t.color.border)
            .when(!skill.description.is_empty(), |d| {
                d.child(
                    div()
                        .debug_selector(|| "skill-lead".into())
                        .text_role(Role::Lead, cx)
                        .text_color(t.color.text)
                        .child(skill.description.clone()),
                )
            })
            .child(div().flex().flex_col().gap(t.space.s1).children(facts))
            .into_any_element()
    }

    /// Where skills are looked for.
    fn skill_folders(&self) -> String {
        let project = match &self.skills_root {
            Some(root) => format!("{}/.aurora/skills", root.replace('\\', "/").trim_end_matches('/')),
            None => "an open project's .aurora/skills".to_string(),
        };
        match &self.skills.global_path {
            Some(global) => format!(
                "A skill is a folder with a SKILL.md, in {} or {}.",
                ui::path_words(&project),
                ui::path_words(global)
            ),
            None => format!("A skill is a folder with a SKILL.md, in {}.", ui::path_words(&project)),
        }
    }
}
