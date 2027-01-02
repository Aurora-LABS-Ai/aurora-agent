//! The frame: the list of pages, the header with search, and the page or the
//! search results.

use std::path::PathBuf;
use std::sync::Arc;

use aurora_host::Host;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::component::input::Escape;
use gpui_kit::*;

use crate::block::Block;
use crate::catalog::{self, PageId, CATALOG};
use crate::look::LookPage;
use crate::pages::about::About;
use crate::pages::agent::{self, Agent};
use crate::pages::diagnostics::Diagnostics;
use crate::pages::lights::Lights;
use crate::pages::preferences::{self, Preferences};
use crate::pages::profile::Profile;
use crate::pages::tools::Tools;
use crate::search;
use crate::store::Store;
use crate::view_state::ViewState;

/// A page that lives outside Settings, opened from a search result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Providers,
    Mcp,
    Skills,
}

impl Destination {
    fn of(page: PageId) -> Option<Self> {
        match page {
            PageId::Providers => Some(Destination::Providers),
            PageId::Mcp => Some(Destination::Mcp),
            PageId::Skills => Some(Destination::Skills),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsEvent {
    /// Not sent now: the window's icon rail is the way out, as in today's
    /// window. Kept so the window that matches on it still builds.
    Back,
    Open(Destination),
    /// Preferences → Notifications: play this tone, as a finished turn would.
    /// The window makes the sound.
    PlayTone { tone: &'static str, volume: u8 },
}

/// The pages drawn here so far.
fn built(page: PageId) -> bool {
    matches!(
        page,
        PageId::Tools
            | PageId::Agent
            | PageId::Preferences
            | PageId::Look
            | PageId::Diagnostics
            | PageId::Lights
            | PageId::Profile
            | PageId::About
    )
}

fn tabs_of(page: PageId) -> &'static [(&'static str, &'static str)] {
    match page {
        PageId::Agent => agent::TABS,
        PageId::Preferences => preferences::TABS,
        _ => &[],
    }
}

pub struct SettingsPage {
    pub(crate) store: Entity<Store>,
    search: Entity<ui::InputState>,
    look: Entity<LookPage>,
    preferences: Entity<Preferences>,
    agent: Entity<Agent>,
    tools: Entity<Tools>,
    diagnostics: Entity<Diagnostics>,
    lights: Entity<Lights>,
    pub(crate) profile: Entity<Profile>,
    pub(crate) about: Entity<About>,
    scroll: ScrollHandle,
    view: ViewState,
    page: PageId,
    /// Why nothing but the look can be changed, said before anyone presses.
    look_only: Option<SharedString>,
}

impl EventEmitter<SettingsEvent> for SettingsPage {}

impl SettingsPage {
    /// `look_folder` is where the native look and the last open page are saved;
    /// with `None` changes to the look show but are not written.
    pub fn new(
        host: Arc<dyn Host>,
        look_folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search =
            cx.new(|cx| ui::InputState::new(window, cx).placeholder("Search settings"));
        cx.subscribe(&search, |this, _, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::Change) {
                this.scroll.set_offset(Point::default());
                cx.notify();
            }
        })
        .detach();
        let view = ViewState::load(look_folder.as_ref());
        let page = view
            .get("page")
            .and_then(PageId::from_key)
            .filter(|p| built(*p))
            .unwrap_or(PageId::Preferences);
        let store = cx.new(|cx| Store::new(host, cx));
        let preferences = cx.new(|cx| Preferences::new(store.clone(), window, cx));
        let look = cx.new(|cx| LookPage::new(look_folder, store.clone(), window, cx));
        cx.observe(&look, |_, _, cx| cx.notify()).detach();
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        cx.observe(&preferences, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&preferences, |_, _, played: &preferences::PlayTone, cx| {
            cx.emit(SettingsEvent::PlayTone {
                tone: played.tone,
                volume: played.volume,
            });
        })
        .detach();
        let agent = cx.new(|cx| Agent::new(store.clone(), window, cx));
        cx.observe(&agent, |_, _, cx| cx.notify()).detach();
        let tools = cx.new(|cx| Tools::new(store.clone(), window, cx));
        cx.observe(&tools, |_, _, cx| cx.notify()).detach();
        let diagnostics = cx.new(|_| Diagnostics::new(store.clone()));
        cx.observe(&diagnostics, |_, _, cx| cx.notify()).detach();
        let lights = cx.new(|cx| Lights::new(store.clone(), window, cx));
        cx.observe(&lights, |_, _, cx| cx.notify()).detach();
        let profile = cx.new(|cx| Profile::new(store.clone(), window, cx));
        cx.observe(&profile, |_, _, cx| cx.notify()).detach();
        let about = cx.new(|_| About::new(store.clone()));
        Self {
            about,
            diagnostics,
            lights,
            profile,
            store,
            search,
            look,
            preferences,
            agent,
            tools,
            scroll: ScrollHandle::new(),
            view,
            page,
            look_only: None,
        }
    }

    /// Say at the top of every page but Look that changes are refused here.
    /// `None` takes the line away.
    pub fn set_look_only(&mut self, why: Option<SharedString>, cx: &mut Context<Self>) {
        self.look_only = why;
        cx.notify();
    }

    /// The line at the top now, if changes are refused.
    pub fn look_only(&self) -> Option<&SharedString> {
        self.look_only.as_ref()
    }

    /// Why changes are refused, under the header where scrolling cannot take it
    /// away. The Look page saves its own file, and About changes nothing: they
    /// have no line.
    fn band(&self, searching: bool, cx: &App) -> Option<AnyElement> {
        let why = self
            .look_only
            .clone()
            .filter(|_| searching || !matches!(self.page, PageId::Look | PageId::About))?;
        let t = theme::get(cx);
        Some(
            div()
                .debug_selector(|| "settings-look-only".into())
                .flex_none()
                .px(t.space.s5)
                .py(t.space.s2)
                .border_b(theme::stroke::HAIRLINE)
                .border_color(t.color.border)
                .text_role(Role::Help, cx)
                .text_color(t.color.warning)
                .child(why)
                .into_any_element(),
        )
    }

    /// The page's tabs, which stay in place while the page scrolls.
    fn tab_row(&self, searching: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tabs = tabs_of(self.page);
        if searching || tabs.is_empty() {
            return None;
        }
        let view = cx.entity();
        let tab = self.tab(self.page);
        let t = theme::get(cx);
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .items_center()
                .px(t.space.s6)
                .pt(t.space.s3)
                .child(
                    div().w_full().max_w(theme::COLUMN_WIDTH).child(
                        ui::tabs("page-tabs", tabs.iter().copied(), tab).on_change(
                            move |value, _, cx| {
                                view.update(cx, |this, cx| this.show_tab(&value, cx));
                            },
                        ),
                    ),
                )
                .into_any_element(),
        )
    }

    /// Read the engine's settings again: call when the page is shown again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| store.reload(cx));
        self.diagnostics.update(cx, |page, cx| page.reload(cx));
    }

    /// Give Diagnostics somewhere to "Send to agent": put the text in the
    /// message box of the open chat (below what is already typed) and close
    /// Settings. Without this the button is not shown.
    pub fn on_send_to_agent(
        &mut self,
        send: impl Fn(String, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.diagnostics.update(cx, |page, cx| {
            page.send = Some(std::rc::Rc::new(send));
            cx.notify();
        });
    }

    /// For the example's captures only: make one change (so a refused save can
    /// be seen) once the settings are read, and scroll the page down.
    #[doc(hidden)]
    pub fn demonstrate(
        &mut self,
        change: bool,
        scroll: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let store = self.store.clone();
        self.tools.update(cx, |tools, cx| tools.open_group("files", cx));
        cx.spawn_in(window, async move |this, cx| {
            // The made-up engine answers at once; give the reads two frames.
            cx.background_executor()
                .timer(std::time::Duration::from_millis(200)) // theme-exempt: example only
                .await;
            if change {
                store.update(cx, |store, cx| {
                    use crate::store::{Loc, THEME_PREFS};
                    store.set(Loc::App("transcriptChapters"), true.into(), cx);
                    store.set(Loc::App("browserTools"), false.into(), cx);
                    store.set(
                        Loc::Pref(THEME_PREFS, "transcriptSpine"),
                        true.into(),
                        cx,
                    );
                    store.set(Loc::App("speechEnabled"), false.into(), cx);
                    store.set(Loc::App("autoApproveTools"), true.into(), cx);
                    store.set(Loc::Tool("file_edit"), "deny".into(), cx);
                });
            }
            let _ = this.update(cx, |this, cx| {
                this.scroll
                    .set_offset(point(Pixels::ZERO, Pixels::from(-scroll)));
                cx.notify();
            });
        })
        .detach();
    }

    /// The open project, for the Code index tab. Call whenever it changes.
    pub fn set_workspace(&mut self, root: Option<String>, cx: &mut Context<Self>) {
        self.agent.update(cx, |agent, cx| agent.set_workspace(root, cx));
    }

    /// The page on screen.
    pub fn page(&self) -> PageId {
        self.page
    }

    /// Show a page (a destination asks the window to open it).
    pub fn open(&mut self, page: PageId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(destination) = Destination::of(page) {
            cx.emit(SettingsEvent::Open(destination));
            return;
        }
        if !built(page) {
            return;
        }
        self.page = page;
        self.view.set("page", page.key());
        self.set_query("", window, cx);
    }

    /// The tab of a page that was open last, or its first.
    pub(crate) fn tab(&self, page: PageId) -> &'static str {
        let tabs = tabs_of(page);
        let saved = self.view.get(&format!("tab.{}", page.key()));
        tabs.iter()
            .map(|(id, _)| *id)
            .find(|id| saved == Some(*id))
            .or(tabs.first().map(|(id, _)| *id))
            .unwrap_or("")
    }

    /// For the example's captures only: Profile's year, with one row open.
    #[doc(hidden)]
    pub fn demonstrate_year(&mut self, row: &str, cx: &mut Context<Self>) {
        self.profile.update(cx, |profile, cx| {
            profile.range = crate::pages::profile::data::Range::Year;
            profile.open = Some(row.to_string());
            cx.notify();
        });
    }

    pub fn show_tab(&mut self, tab: &str, cx: &mut Context<Self>) {
        self.view.set(&format!("tab.{}", self.page.key()), tab);
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    /// Open with a search already typed (the command center hands one over).
    pub fn set_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let query = query.to_string();
        let typing = !query.is_empty();
        self.search.update(cx, |state, cx| {
            state.set_value(query, window, cx);
            if typing {
                state.focus(window, cx);
            }
        });
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().to_string()
    }

    #[cfg(test)]
    pub(crate) fn icon_select(&self, cx: &App) -> Entity<ui::SelectState<ui::Choices>> {
        self.look.read(cx).icons.select.clone()
    }

    #[cfg(test)]
    pub(crate) fn tool_icon_select(&self, cx: &App) -> Entity<ui::SelectState<ui::Choices>> {
        self.look.read(cx).tool_icons.select.clone()
    }

    #[cfg(test)]
    pub(crate) fn look_message(&self, cx: &App) -> Option<String> {
        self.look.read(cx).problem().map(|p| p.to_string())
    }

    #[cfg(test)]
    pub(crate) fn focus_model_id(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preferences
            .update(cx, |p, cx| p.focus_model_id(window, cx));
    }

    /// A page whose feature is off is gone from the list and from search.
    fn shown(&self, page: PageId, cx: &App) -> bool {
        page != PageId::Lights || self.store.read(cx).lights_feature() == Some(true)
    }

    /// Every row of a page, all tabs.
    pub(crate) fn page_blocks(&self, page: PageId, cx: &mut Context<Self>) -> Vec<Block> {
        match page {
            PageId::Agent => self.agent.update(cx, |p, cx| p.blocks(cx)),
            PageId::Preferences => self.preferences.update(cx, |p, cx| p.blocks(cx)),
            PageId::Look => self.look.update(cx, |look, cx| look.blocks(cx)),
            PageId::Tools => self.tools.update(cx, |p, cx| p.blocks(cx)),
            PageId::Diagnostics => self.diagnostics.update(cx, |p, cx| p.blocks(cx)),
            PageId::Lights => self.lights.update(cx, |p, cx| p.blocks(cx)),
            // About and Profile draw themselves: neither is rows.
            _ => Vec::new(),
        }
    }

    fn look_problem(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let problem = self.look.read(cx).problem()?;
        Some(ui::inline_error(problem, cx).into_any_element())
    }

    fn results(&self, typed: &str, query: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = Vec::new();
        let mut vocabulary: Vec<String> = Vec::new();

        for entry in CATALOG {
            if !self.shown(entry.id, cx) {
                continue;
            }
            let destination = Destination::of(entry.id);
            if destination.is_none() && !built(entry.id) {
                continue;
            }
            vocabulary.extend(search::words_of(&entry.text()));
            let page_hit = entry.matches(query);
            let name = format!("{} {}", entry.nav_label, entry.title);
            let mut found = Vec::new();
            // As today, Tools and Profile are offered as places to go, not row
            // by row.
            let blocks = if matches!(entry.id, PageId::Tools | PageId::Profile) {
                Vec::new()
            } else {
                self.page_blocks(entry.id, cx)
            };
            for block in blocks {
                vocabulary.extend(search::words_of(&block.words()));
                if let Some(block) = block.filtered(&name, query) {
                    found.push(block);
                }
            }
            if found.is_empty() && !page_hit {
                continue;
            }
            let id = entry.id;
            let heading = ui::nav_item(
                SharedString::from(format!("result-{}", id.key())),
                entry.icon,
                format!("{}  ·  Open", entry.nav_label),
                false,
                cx,
            )
            .on_click(cx.listener(move |this, _, window, cx| this.open(id, window, cx)));
            let t = theme::get(cx);
            let gap = t.space.s3;
            let mut group = div().flex().flex_col().gap(gap).child(heading);
            if found.is_empty() {
                group = group.child(
                    div()
                        .px(t.space.s2h)
                        .text_role(Role::Help, cx)
                        .text_color(t.color.text_subtle)
                        .child(entry.description),
                );
            }
            if entry.id == PageId::Look {
                group = group.children(self.look_problem(cx));
            }
            group = group.children(found.into_iter().map(Block::into_section));
            out.push(group.into_any_element());
        }

        if out.is_empty() {
            out.push(self.nothing(typed, query, &vocabulary, cx));
        }
        out
    }

    fn nothing(
        &self,
        typed: &str,
        query: &str,
        vocabulary: &[String],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme::get(cx).clone();
        let fix = search::suggest(query, vocabulary);
        let hint = match &fix {
            Some(word) => format!("Did you mean “{word}”?"),
            None => "Try one word for what the setting does, such as “approval”, “font”, “shortcut” or “model”.".into(),
        };
        let fix = fix.map(|word| {
            ui::button("fix", format!("Search “{word}”"), ui::ButtonKind::Primary, cx).on_click(
                cx.listener(move |this, _, window, cx| this.set_query(&word, window, cx)),
            )
        });
        let clear = ui::button("clear", "Clear search", ui::ButtonKind::Secondary, cx)
            .on_click(cx.listener(|this, _, window, cx| this.set_query("", window, cx)));
        let action = div()
            .flex()
            .gap(t.space.s2)
            .children(fix)
            .child(clear)
            .into_any_element();
        ui::empty_state(
            format!("No settings match “{typed}”"),
            hint,
            Some(action),
            cx,
        )
        .into_any_element()
    }

    /// What the engine could not give, said above the page.
    fn reading(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let store = self.store.read(cx);
        let errors: Vec<String> = store
            .load_errors
            .iter()
            .map(|(what, why)| format!("Could not read the {what}: {why}"))
            .collect();
        let waiting = !store.loaded() && errors.is_empty();
        let t = theme::get(cx).clone();
        let mut out: Vec<AnyElement> = Vec::new();
        if waiting {
            out.push(
                div()
                    .text_color(t.color.text_subtle)
                    .child("Reading your settings…")
                    .into_any_element(),
            );
        }
        if !errors.is_empty() {
            let retry = ui::button("reload", "Try again", ui::ButtonKind::Secondary, cx)
                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx)));
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(t.space.s2)
                    .children(errors.into_iter().map(|e| ui::inline_error(e, cx)))
                    .child(retry)
                    .into_any_element(),
            );
        }
        out
    }

    fn content(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let page = self.page;
        // Nothing on it is a setting, and nothing on it is read.
        if page == PageId::About {
            return vec![self.about.update(cx, |about, cx| about.view(cx))];
        }
        let mut out: Vec<AnyElement> = Vec::new();
        if page != PageId::Look {
            out.extend(self.reading(cx));
        }
        // A board of figures and charts, not rows.
        if page == PageId::Profile {
            out.push(self.profile.update(cx, |profile, cx| profile.view(cx)));
            return out;
        }
        let tab = self.tab(page);
        if page == PageId::Look {
            out.extend(self.look_problem(cx));
        }
        out.extend(
            self.page_blocks(page, cx)
                .into_iter()
                .filter(|b| b.tab == tab)
                .map(|b| b.into_section().into_any_element()),
        );
        out
    }

    fn nav(&self, searching: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let mut groups: Vec<(&'static str, Vec<PageId>)> = Vec::new();
        for entry in CATALOG {
            if !built(entry.id) || !self.shown(entry.id, cx) {
                continue;
            }
            match groups.iter_mut().find(|(g, _)| *g == entry.group) {
                Some((_, pages)) => pages.push(entry.id),
                None => groups.push((entry.group, vec![entry.id])),
            }
        }
        let items: Vec<(&'static str, Vec<AnyElement>)> = groups
            .into_iter()
            .map(|(group, pages)| {
                let items = pages
                    .into_iter()
                    .map(|id| {
                        let entry = catalog::entry(id);
                        ui::nav_item(
                            id.key(),
                            entry.icon,
                            entry.nav_label,
                            !searching && id == self.page,
                            cx,
                        )
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.open(id, window, cx)),
                        )
                        .into_any_element()
                    })
                    .collect();
                (group, items)
            })
            .collect();

        let t = theme::get(cx);
        let heading = |text: &'static str| {
            div()
                .text_role(Role::Label, cx)
                .text_color(t.color.text_subtle)
                .child(text)
        };
        let list = div()
            .flex()
            .flex_col()
            .h_full()
            .pt(t.space.s2)
            .px(t.space.s2)
            .pb(t.space.s2)
            .gap(t.space.s3)
            .child(
                div()
                    .px(t.space.s2h)
                    .pt(t.space.s2)
                    .child(heading("Aurora Agent"))
                    .child(
                        div()
                            .text_role(Role::AppName, cx)
                            .child("Settings"),
                    ),
            )
            .children(items.into_iter().map(|(group, items)| {
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space.half)
                    .child(div().px(t.space.s2h).pb(t.space.s1).child(heading(group)))
                    .children(items)
            }));
        // In a short window the last pages are reached by scrolling, under the
        // shared bar, which lies on none of them.
        div()
            .flex()
            .flex_col()
            .flex_none()
            .h_full()
            .w(theme::MENU_WIDTH)
            .child(ui::scroll_list("settings-nav", list))
    }
}

impl Render for SettingsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The page being looked at may have just been switched off. Not before
        // the switch has been read: a remembered Lights page would be lost.
        if self.page == PageId::Lights && self.store.read(cx).lights_feature() == Some(false) {
            self.page = PageId::Preferences;
        }
        let typed = self.search.read(cx).value().trim().to_string();
        let query = search::normalize(&typed);
        let searching = !query.is_empty();

        let content: Vec<AnyElement> = if searching {
            let mut out = self.reading(cx);
            out.extend(self.results(&typed, &query, cx));
            out
        } else {
            self.content(cx)
        };
        let reset_all = (!searching && self.page == PageId::Look).then(|| {
            self.look
                .update(cx, |look, cx| look.reset_all(cx).into_any_element())
        });

        let board = !searching && self.page == PageId::Profile;
        let nav = self.nav(searching, cx);
        let band = self.band(searching, cx);
        let tab_row = self.tab_row(searching, cx);

        let t = theme::get(cx);
        let entry = catalog::entry(self.page);
        let (eyebrow, title) = if searching {
            ("Search", format!("Results for “{typed}”"))
        } else {
            (entry.group, entry.title.to_string())
        };

        let header = div()
            .flex()
            .flex_none()
            // Where they do not fit side by side, the search box takes a line
            // of its own, as on Plugins: neither it nor the title is cut.
            .flex_wrap()
            .items_center()
            .gap(t.space.s4)
            .px(t.space.s5)
            .py(t.space.s3)
            .border_b(theme::stroke::HAIRLINE)
            .border_color(t.color.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_grow(1.0)
                    .min_w_0()
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_role(Role::Label, cx)
                            .text_color(t.color.text_subtle)
                            .child(eyebrow),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_role(Role::Page, cx)
                            .child(title),
                    ),
            )
            .children(reset_all)
            .child(
                // Escape clears the search.
                div()
                    .min_w_0()
                    .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                        if !this.search.read(cx).value().is_empty() {
                            cx.stop_propagation();
                            this.set_query("", window, cx);
                        }
                    }))
                    .child(ui::search(&self.search).width(theme::MENU_WIDTH * 1.25)),
            );

        let main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .m(t.space.s2)
            .rounded(t.radius.lg)
            .border(theme::stroke::HAIRLINE)
            .border_color(t.color.border)
            .bg(t.color.conversation)
            .overflow_hidden()
            .child(header)
            .children(band)
            .children(tab_row)
            .child(ui::with_scroll_bars(
                "settings-content-bar",
                div()
                    .id("settings-content")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .px(t.space.s6)
                            .py(t.space.s6)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .w_full()
                                    // Profile's board takes the room rows would waste.
                                    .max_w(if board {
                                        theme::BOARD_WIDTH
                                    } else {
                                        theme::COLUMN_WIDTH
                                    })
                                    .gap(t.space.s6)
                                    .children(content),
                            ),
                    ),
                &self.scroll,
            )
            .flex_1());

        div()
            .size_full()
            .flex()
            .bg(t.color.rail)
            .text_color(t.color.text)
            .text_role(Role::Name, cx)
            .child(nav)
            .child(main)
    }
}
