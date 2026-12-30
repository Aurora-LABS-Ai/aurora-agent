//! The skills on the left: what is equipped for this project first, then the
//! rest by where they come from.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::*;

use super::{Skill, MAX_EQUIPPED};
use crate::page::PluginsPage;
use crate::parts::{self, Pick};

impl PluginsPage {
    pub(crate) fn skills_list(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut list = vec![self.loadout(cx)];
        let root = self.skills_root.clone();
        if self.skills.toggles.is_some() {
            for skill in &self.skills.list {
                let key = &skill.storage_key;
                let equipped = self.skills.equipped_saved(root.as_deref(), key);
                self.skills.placed.entry(key.clone()).or_insert(equipped);
            }
        }
        let query = self.skills.query.read(cx).value().to_string();
        let shown: Vec<Skill> =
            self.skills.list.iter().filter(|s| s.matches(&query)).cloned().collect();
        if shown.is_empty() {
            let words = if !self.skills.loaded {
                "Reading the skills…"
            } else if query.trim().is_empty() {
                "No skills found."
            } else {
                "No skill matches."
            };
            let pad = theme::get(cx).space.s2h;
            list.push(div().px(pad).child(parts::note(words, cx)).into_any_element());
            return list;
        }
        let chosen = self.skills.current(root.as_deref()).map(|s| s.storage_key.clone());
        let first = |skill: &Skill| self.skills.placed.get(&skill.storage_key) == Some(&true);
        let (equipped, rest): (Vec<_>, Vec<_>) = shown.into_iter().partition(first);
        let of = |source: &str| rest.iter().filter(|s| s.source == source).cloned().collect::<Vec<_>>();
        let known = ["workspace", "global"];
        let builtin: Vec<Skill> =
            rest.iter().filter(|s| !known.contains(&s.source.as_str())).cloned().collect();
        let mut at = 0;
        for (name, skills) in [
            ("Equipped", equipped),
            ("In this project", of("workspace")),
            ("For all projects", of("global")),
            ("Built-in", builtin),
        ] {
            if skills.is_empty() {
                continue;
            }
            let rows = skills
                .iter()
                .map(|skill| {
                    let row = self.skill_line(at, skill, chosen.as_deref(), cx);
                    at += 1;
                    row
                })
                .collect();
            list.push(parts::group(name, rows, cx));
        }
        list
    }

    /// How many are equipped, and the switch for all of them.
    fn loadout(&self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.skills.equipped_count(self.skills_root.as_deref());
        let page = cx.entity();
        let t = theme::get(cx);
        div()
            .flex()
            .items_center()
            .gap(t.space.s2)
            .px(t.space.s2h)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_role(Role::Name, cx)
                            .child(format!("{count} of {MAX_EQUIPPED} equipped")),
                    )
                    .child(
                        parts::note(
                            if self.skills.on {
                                "Offered to the agent in this project"
                            } else {
                                "Paused: none is offered"
                            },
                            cx,
                        )
                        .text_role(Role::Quiet, cx),
                    ),
            )
            .child(
                ui::switch("skills-on", self.skills.on, "Use skills")
                    .disabled(self.skills.toggles.is_none() || self.skills.saving)
                    .on_change(move |on, _, cx| {
                        page.update(cx, |page, cx| page.switch_skills(on, cx));
                    }),
            )
            .into_any_element()
    }

    /// Whether `skill` is equipped, and whether that can be changed now.
    pub(super) fn equip_state(&self, skill: &Skill) -> (bool, bool) {
        let root = self.skills_root.as_deref();
        let equipped = self.skills.equipped(root, &skill.storage_key);
        let full = self.skills.equipped_count(root) >= MAX_EQUIPPED;
        let locked = self.skills.toggles.is_none()
            || self.skills.saving
            || !self.skills.on
            || (full && !equipped);
        (equipped, locked)
    }

    fn skill_line(
        &self,
        at: usize,
        skill: &Skill,
        chosen: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (equipped, locked) = self.equip_state(skill);
        let page = cx.entity();
        let (key, opened) = (skill.storage_key.clone(), skill.storage_key.clone());
        let switch = ui::switch(("equip", at), equipped, format!("Equip {}", skill.name))
            .disabled(locked)
            .on_change(move |on, _, cx| {
                page.update(cx, |page, cx| page.equip(key.clone(), on, cx));
            });
        Pick {
            id: ("skill", at).into(),
            chosen: chosen == Some(skill.storage_key.as_str()),
            name: skill.name.clone().into(),
            under: (!skill.description.is_empty()).then(|| skill.description.clone().into()),
            dot: None,
            side: None,
            quiet: false,
            control: Some(switch.into_any_element()),
        }
        .row(cx)
        .on_click(cx.listener(move |this, _, _, cx| this.open_skill(&opened, cx)))
        .into_any_element()
    }
}
