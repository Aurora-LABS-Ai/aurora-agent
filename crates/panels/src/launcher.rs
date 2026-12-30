//! New tab: the panels that work, the project's own scripts to run in a
//! terminal, and (in `addresses`) the running servers and recent pages.
use aurora_theme::{Role, TextRole};
use super::{Dock, Kind, Page, Tab};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::json;

/// How many script rows show before the box scrolls (today's `6.5 * 36px`):
/// the half row says there are more.
const SCRIPT_ROWS: f32 = 6.5;

/// One row of `project_run_scripts`: a script the project's own files declare.
#[derive(Clone, Deserialize)]
pub(super) struct Script {
    name: String,
    /// Typed into the terminal as it is.
    command: String,
    /// The file it came from.
    source: String,
    /// What the script does, when the file says.
    #[serde(default)]
    detail: Option<String>,
}

#[derive(Default)]
pub(super) struct Scripts {
    /// The New tab these were read for.
    tab: Option<super::Id>,
    found: Vec<Script>,
    error: Option<String>,
    _read: Option<Task<()>>,
}

impl Dock {
    fn options(&self) -> impl Iterator<Item = Kind> + '_ {
        Kind::choices(self.layout.surface)
            .iter()
            .copied()
            .filter(|&k| self.registry.supports(k) && (k != Kind::Agents || self.agents_enabled))
    }

    /// The folder scripts are read from and started in.
    fn project(&self) -> Option<String> {
        if self.layout.surface != super::Surface::Build || self.registry.terminal.is_none() {
            return None;
        }
        self.registry
            .terminal
            .clone()
            .flatten()
            .filter(|root| !root.is_empty())
    }

    /// Read the project's scripts when a New tab is shown.
    pub(super) fn read_scripts(&mut self, tab: super::Id, cx: &mut Context<Self>) {
        if self.scripts.tab == Some(tab) {
            return;
        }
        self.scripts = Scripts {
            tab: Some(tab),
            ..Default::default()
        };
        let Some(root) = self.project() else {
            return;
        };
        let host = self.host.clone();
        self.scripts._read = Some(cx.spawn(async move |this, cx| {
            let answer = host
                .call("project_run_scripts", json!({ "root": root }))
                .await
                .and_then(|v| serde_json::from_value::<Vec<Script>>(v).map_err(|e| e.to_string()));
            let _ = this.update(cx, |dock, cx| {
                match answer {
                    Ok(found) => dock.scripts.found = found,
                    Err(error) => {
                        dock.scripts.error =
                            Some(format!("Could not read this project's scripts: {error}"))
                    }
                }
                cx.notify();
            });
        }));
    }

    /// The New tab becomes what was picked on it. A second Browser is a page
    /// of its own; the returned key says which.
    pub(super) fn launch(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if !self.options().any(|k| k == kind) {
            return None;
        }
        let id = self.active()?;
        let mut tab = Tab::panel(kind);
        if kind == Kind::Browser {
            tab.key = self.layout.page_key();
        }
        let key = tab.key.clone();
        if !self.layout.insert(tab, Some(id)) {
            return None;
        }
        self.sync(window, cx);
        self.focus.focus(window, cx);
        Some(key)
    }

    fn run(&mut self, script: &Script, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(root), Some(term)) = (self.project(), self.shells(cx)) else {
            return;
        };
        // The session first, so showing the panel starts no spare shell.
        term.update(cx, |t, cx| {
            t.start_at(root, &script.name, Some(script.command.clone()), cx)
        });
        let _ = self.launch(Kind::Terminal, window, cx);
    }

    pub(super) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Page::New { input, .. }) = self.page.current() else {
            return;
        };
        let text = input.read(cx).value().to_string();
        let kind = self
            .options()
            .find(|k| k.label().eq_ignore_ascii_case(text.trim()));
        // "files" opens Files; "files.com" goes to the site.
        if let Some(kind) = kind {
            let _ = self.launch(kind, window, cx);
        } else if !text.trim().is_empty() {
            self.open_address(crate::normalize_address(&text), window, cx);
        }
    }

    pub(super) fn heading(words: &str, cx: &App) -> Div {
        let t = theme::get(cx);
        div()
            .text_role(Role::Quiet, cx)
            .text_role(Role::Label, cx)
            .text_color(t.color.text_subtle)
            .child(words.to_string())
    }

    pub(super) fn launcher(
        &self,
        input: &Entity<ui::InputState>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let t = theme::get(cx);
        let mut page = div()
            .id("panel-launcher")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.launcher_scroll)
            .px(t.space.s4)
            .py(t.space.s3)
            .gap(t.space.s4);
        if self.options().next().is_none() {
            return page
                .child(ui::empty_state(
                    "No panels available",
                    "Close this tab to return to your conversation.",
                    None,
                    cx,
                ))
                .into_any_element();
        }
        let text = input.read(cx).value().to_string();
        let query = text.trim().to_lowercase();
        let mut results = self
            .options()
            .filter(|k| k.label().to_lowercase().contains(&query))
            .peekable();
        let scripts: Vec<&Script> = self
            .scripts
            .found
            .iter()
            .filter(|s| {
                format!("{} {}", s.name, s.command)
                    .to_lowercase()
                    .contains(&query)
            })
            .collect();
        page = page.child(
            div()
                .flex_none()
                // As wide as the rows under it, as today.
                .child(ui::search(input).full()),
        );
        let (addresses, listed) = self.address_sections(&query, cx);
        if !query.is_empty() && results.peek().is_none() && scripts.is_empty() && !listed {
            let words = if self.browsing() {
                format!("Press Enter to open {}", crate::normalize_address(&text))
            } else {
                format!("No panel is called “{}”.", text.trim())
            };
            return page
                .child(div().text_color(t.color.text_muted).child(words))
                .into_any_element();
        }
        if results.peek().is_some() {
            let tiles = div()
                .flex()
                .flex_wrap()
                .gap(t.space.s2)
                .children(results.map(|kind| {
                    let tile = ui::button(("new-choice", kind as usize), "", ui::ButtonKind::Ghost, cx)
                        // Today's `minmax(96px, ..)`, and wider for a longer
                        // name. Not from the control scale: "compact" would
                        // shrink the tile and not its word.
                        .min_w(theme::MENU_WIDTH * 0.4)
                        .h_auto()
                        .p(t.space.s2)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(t.space.s2)
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(t.control.xl.height)
                                        .bg(t.color.field)
                                        .shadow(t.shadow.control.clone())
                                        .rounded(t.radius.lg)
                                        .text_color(t.color.text)
                                        .child(ui::icon(kind.icon()).size(theme::icon::XL)),
                                )
                                .child(
                                    div()
                                        .debug_selector(move || {
                                            format!("tile-label-{}", kind.label())
                                        })
                                        .text_role(Role::Name, cx)
                                        .whitespace_nowrap()
                                        .child(kind.label()),
                                ),
                        )
                        .on_click(
                            cx.listener(move |dock, _, window, cx| {
                                let _ = dock.launch(kind, window, cx);
                            }),
                        );
                    div()
                        .debug_selector(move || format!("tile-{}", kind.label()))
                        .flex_none()
                        .child(tile)
                }));
            page = page.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space.s1)
                    .flex_none()
                    .child(Self::heading("Open in panel", cx))
                    .child(tiles),
            );
        }
        if let Some(error) = &self.scripts.error {
            page = page.child(div().flex_none().child(ui::inline_error(error.clone(), cx)));
        }
        if !scripts.is_empty() {
            let mut sources: Vec<&str> = Vec::new();
            for s in &scripts {
                if !sources.contains(&s.source.as_str()) {
                    sources.push(&s.source);
                }
            }
            let rows = scripts.iter().enumerate().map(|(i, script)| {
                let script = (*script).clone();
                div()
                    .id(("run-script", i))
                    .debug_selector(move || format!("run-script-{i}"))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space.s2)
                    .w_full()
                    .px(t.space.s2)
                    .h(t.control.lg.height)
                    .rounded(t.control.md.radius)
                    .cursor_pointer()
                    .hover(|d| d.bg(t.color.hover))
                    .tooltip(ui::tooltip(match &script.detail {
                        Some(detail) => format!("{}\n{detail}", script.command),
                        None => script.command.clone(),
                    }))
                    .child(
                        div()
                            .flex_none()
                            .text_color(t.color.text_subtle)
                            .child(ui::icon(ui::Name::Terminal).size(theme::icon::MD)),
                    )
                    // A long name is cut so the command stays in sight.
                    .child(
                        div()
                            .min_w_0()
                            // At most three fifths of the row: the command
                            // keeps the rest.
                            .max_w(relative(0.6))
                            .truncate()
                            .text_color(t.color.text)
                            .child(script.name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_role(Role::Quiet, cx)
                            .text_color(t.color.text_muted)
                            .child(script.command.clone()),
                    )
                    .on_click(cx.listener(move |dock, _, window, cx| dock.run(&script, window, cx)))
            });
            page = page.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space.s1)
                    .flex_none()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(t.space.s2)
                            .child(Self::heading("Run in terminal", cx))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_role(Role::Quiet, cx)
                                    .text_color(t.color.text_subtle)
                                    .child(sources.join(" · ")),
                            ),
                    )
                    // A box of its own, as today: a long list of scripts must
                    // not push "Running" off the page.
                    .child(crate::fit(
                        "scripts-bar",
                        div()
                            .id("run-scripts")
                            .debug_selector(|| "run-scripts".into())
                            .flex()
                            .flex_col()
                            .gap(t.space.s1)
                            .max_h(t.control.lg.height * SCRIPT_ROWS)
                            .overflow_y_scroll()
                            .track_scroll(&self.scripts_scroll)
                            .children(rows),
                        &self.scripts_scroll,
                    )),
            );
        }
        page.children(addresses).into_any_element()
    }
}
