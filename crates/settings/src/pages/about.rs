//! About: the big word, who makes Aurora, which version this is, and who worked
//! on it (card 2 of `Documents/aurora-about-designs.html`, Alvan, 2026-12-30).

use std::path::Path;

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use chrono::NaiveDate;
use gpui_kit::*;
use serde_json::{json, Value};

use crate::store::Store;

const MAKER: &str = "Aurora Labs";
const HOME: &str = "https://github.com/Aurora-LABS-Ai/aurora-agent";
const LICENSE: &str = "https://github.com/Aurora-LABS-Ai/aurora-agent/blob/main/LICENSE";

/// Who worked on Aurora, in the order and the words Alvan gave.
const CONTRIBUTORS: [(&str, &str, &[&str]); 3] = [
    ("anthropic", "Anthropic", &["Claude Opus 5.5", "Claude Opus 5.6", "Claude Fable 5.2"]),
    ("openai", "OpenAI", &["Astra 6", "Astra 6.2", "Astra 6.3"]),
    ("google", "Google", &["Gemini 4 Neon"]),
];

/// The file the installer puts beside the program. The program cannot know its
/// own number: it is only given when the installer is made.
const FILE: &str = "release.json";

/// Which Aurora this is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Release {
    version: Option<String>,
    built: Option<NaiveDate>,
    commit: Option<String>,
}

impl Release {
    fn of_this_program() -> Self {
        let beside = std::env::current_exe().ok();
        beside.as_deref().and_then(Path::parent).map(Self::in_folder).unwrap_or_default()
    }

    fn in_folder(folder: &Path) -> Self {
        // No file: a program that was built and not installed.
        std::fs::read_to_string(folder.join(FILE)).map(|text| Self::read(&text)).unwrap_or_default()
    }

    fn read(text: &str) -> Self {
        let said: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
        let word = |key: &str| said[key].as_str().map(str::trim).filter(|w| !w.is_empty()).map(str::to_string);
        Self {
            version: word("version"),
            built: word("built").and_then(|day| NaiveDate::parse_from_str(&day, "%Y-%m-%d").ok()),
            commit: word("commit"),
        }
    }

    /// "Version 0.1.12 · 30 December 2026".
    fn words(&self) -> String {
        let Some(version) = &self.version else {
            return "Development build".into();
        };
        match self.built {
            Some(day) => format!("Version {version} \u{00b7} {}", day.format("%-d %B %Y")),
            None => format!("Version {version}"),
        }
    }

    /// What a bug report needs.
    fn details(&self, system: &Value) -> String {
        let mut lines = vec![format!("Aurora Agent, {}", self.words())];
        if let Some(commit) = &self.commit {
            lines.push(format!("Built from {commit}"));
        }
        let part = |key: &str| system[key].as_str().filter(|w| !w.is_empty() && *w != "unknown");
        if let Some(name) = part("os") {
            // Never the PC's name, which the same answer holds.
            let all = [Some(name), part("osVersion").or(part("os_version")), part("arch")];
            lines.push(all.into_iter().flatten().collect::<Vec<_>>().join(" "));
        }
        lines.join("\n")
    }
}

pub(crate) struct About {
    store: Entity<Store>,
    release: Release,
    /// Made when the page is first looked at, so its light runs only then.
    mark: Option<Entity<ui::Wordmark>>,
}

impl About {
    pub fn new(store: Entity<Store>) -> Self {
        Self { store, release: Release::of_this_program(), mark: None }
    }

    #[cfg(test)]
    pub fn set_release(&mut self, text: &str) {
        self.release = Release::read(text);
    }

    fn copy(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (host, release) = (self.store.read(cx).host.clone(), self.release.clone());
        cx.spawn_in(window, async move |_, cx| {
            // Without the system's words the version still goes.
            let system = host.call("get_system_info", json!({})).await.unwrap_or_default();
            // Fails only once the window is gone.
            let _ = cx.update(|window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(release.details(&system)));
                ui::toast(window, cx, ui::Tone::Success, "Copied");
            });
        })
        .detach();
    }

    pub fn view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mark = self.mark.get_or_insert_with(|| cx.new(ui::Wordmark::new)).clone();
        let t = theme::get(cx).clone();
        let (color, space) = (t.color, t.space);

        let word = div()
            .debug_selector(|| "about-word".into())
            .flex()
            .font_family(t.display_font.clone())
            .text_size(theme::WORDMARK_ABOUT)
            .font_weight(theme::WEIGHT_BOLD)
            .line_height(relative(theme::LINE_TIGHT))
            .whitespace_nowrap()
            .text_color(color.border_strong)
            .child(mark);

        let link = |id: &'static str, name: &'static str, to: &'static str, cx: &App| {
            ui::button(id, name, ui::ButtonKind::Secondary, cx).on_click(move |_, window, cx| ui::open_link(to, window, cx))
        };
        let actions = div()
            .flex()
            .flex_wrap()
            .gap(space.s2)
            .child(
                ui::button("about-copy", "Copy details", ui::ButtonKind::Secondary, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.copy(window, cx))),
            )
            .child(link("about-github", "GitHub", HOME, cx))
            .child(link("about-license", "License", LICENSE, cx));
        let maker = div()
            .flex()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap(space.s4)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_role(Role::Section, cx).child(MAKER))
                    .child(
                        div()
                            .debug_selector(|| "about-version".into())
                            .text_role(Role::Help, cx)
                            .text_color(color.text_muted)
                            .child(self.release.words()),
                    ),
            )
            .child(actions);

        let labs = CONTRIBUTORS.map(|(key, name, models)| {
            let logo = ui::brand::detect(ui::brand::Who { id: key, name, ..Default::default() })
                .map(|brand| ui::brand::mark(brand, theme::icon::LG, color.text));
            div()
                .debug_selector(move || format!("about-{key}"))
                .flex()
                .flex_col()
                .flex_1()
                // Narrower than this they go under each other.
                .min_w(theme::MENU_WIDTH * 0.6)
                .gap(space.s1)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space.s2)
                        .pb(space.s1)
                        .text_role(Role::Strong, cx)
                        .children(logo)
                        .child(name),
                )
                .children(models.iter().map(|model| {
                    div().text_role(Role::Name, cx).text_color(color.text_muted).child(*model)
                }))
        });

        div()
            .flex()
            .flex_col()
            .child(word)
            .child(maker)
            .child(
                div()
                    .mt(space.s6 * 1.5)
                    .pt(space.s4)
                    .border_t(theme::stroke::HAIRLINE)
                    .border_color(color.border)
                    .flex()
                    .flex_col()
                    .gap(space.s4)
                    .child(
                        div()
                            .text_role(Role::Strong, cx)
                            .text_color(color.text_subtle)
                            .child("Contributors"),
                    )
                    .child(div().flex().flex_wrap().gap(space.s5).children(labs)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Release, CONTRIBUTORS, FILE};
    use serde_json::json;

    const TEXT: &str = r#"{"version":"0.1.12","built":"2026-12-30","commit":"0123456789"}"#;

    #[test]
    fn the_installers_file_says_which_aurora_this_is() {
        let folder = std::env::temp_dir().join(format!("aurora-about-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(Release::in_folder(&folder).words(), "Development build");
        // As PowerShell may write it, with a mark in front.
        std::fs::write(folder.join(FILE), format!("\u{feff}{TEXT}\r\n")).unwrap();
        assert_eq!(Release::in_folder(&folder).words(), "Version 0.1.12 \u{00b7} 30 December 2026");
        std::fs::write(folder.join(FILE), "broken").unwrap();
        assert_eq!(Release::in_folder(&folder).words(), "Development build");
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(Release::read(r#"{"version":"0.2.0","built":"soon"}"#).words(), "Version 0.2.0");
    }

    #[test]
    fn copied_details_name_the_system_and_never_the_pc() {
        let system = json!({ "os": "windows", "osVersion": "10.0.26200", "arch": "x86_64", "hostname": "MY-PC" });
        let said = Release::read(TEXT).details(&system);
        assert_eq!(
            said,
            "Aurora Agent, Version 0.1.12 \u{00b7} 30 December 2026\nBuilt from 0123456789\nwindows 10.0.26200 x86_64"
        );
        assert_eq!(Release::default().details(&json!(null)), "Aurora Agent, Development build");
    }

    #[test]
    fn every_contributor_has_a_logo() {
        for (key, name, models) in CONTRIBUTORS {
            let who = aurora_ui::brand::Who { id: key, name, ..Default::default() };
            assert_eq!(aurora_ui::brand::detect(who).map(|b| b.key()), Some(key), "{name}");
            assert!(!models.is_empty());
        }
    }
}
