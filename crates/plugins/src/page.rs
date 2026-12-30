//! The page: one list on the left (servers or skills, what is on first), and
//! everything about the chosen one on the right. Nothing has to be opened to be
//! seen, and nothing is listed twice.

use std::sync::Arc;

use aurora_host::Host;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::mcp::McpState;
use crate::parts;
use crate::skills::SkillsState;

/// The two lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Mcp,
    Skills,
}

pub enum PluginsEvent {
    /// Not sent now: the window's icon rail is the way out, as in today's
    /// window. Kept so the window that matches on it still builds.
    Back,
}

pub struct PluginsPage {
    pub(crate) host: Arc<dyn Host>,
    pub(crate) tab: Tab,
    pub(crate) workspace: Option<String>,
    /// The project whose skills are listed and equipped. The same as
    /// `workspace`, unless the window gave only this one.
    pub(crate) skills_root: Option<String>,
    pub(crate) mcp: McpState,
    pub(crate) skills: SkillsState,
    /// Why nothing can be changed here, said before anyone presses.
    pub(crate) look_only: Option<SharedString>,
}

impl EventEmitter<PluginsEvent> for PluginsPage {}

/// What the right side shows of the chosen one.
pub(crate) struct Sheet {
    pub title: SharedString,
    /// Its state in a few words, under the title.
    pub words: String,
    pub controls: Option<AnyElement>,
    pub main: Vec<AnyElement>,
    /// Beside `main` in a wide window, under it in a narrow one.
    pub side: Vec<AnyElement>,
    /// How wide it all may get. It stands in the middle of what is left.
    pub width: Pixels,
}

impl PluginsPage {
    /// Say at the top of the page that changes are refused here. `None` takes
    /// the line away.
    pub fn set_look_only(&mut self, why: Option<SharedString>, cx: &mut Context<Self>) {
        self.look_only = why;
        cx.notify();
    }

    pub fn new(host: Arc<dyn Host>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mcp = McpState::new(window, cx);
        let skills = SkillsState::new(window, cx);
        let mut page = Self {
            host,
            tab: Tab::Mcp,
            workspace: None,
            skills_root: None,
            mcp,
            skills,
            look_only: None,
        };
        page.watch_servers(cx);
        page.load_servers(false, cx);
        page.load_skills(cx);
        page
    }

    /// The open project: its `.mcp.json` servers and its skills.
    pub fn set_workspace(&mut self, root: Option<String>, cx: &mut Context<Self>) {
        if self.workspace == root {
            return;
        }
        self.workspace = root.clone();
        self.send_workspace(cx);
        self.set_skills_project(root, cx);
    }

    /// The open project for the skills alone, for a window that must not make
    /// the engine start that project's servers. Told each time the page is
    /// shown, so what is on moves to the top now and not under the pointer.
    pub fn set_skills_project(&mut self, root: Option<String>, cx: &mut Context<Self>) {
        self.skills_root = root;
        self.skills.removed = None;
        self.mcp.placed.clear();
        self.skills.placed.clear();
        self.load_skills(cx);
    }

    /// Show one of the lists.
    pub fn show(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.mcp.open = None;
        self.mcp.adding = false;
        self.mcp.editor = None;
        self.mcp.placed.clear();
        self.skills.placed.clear();
        cx.notify();
    }

    /// Put the example on one of its views, for a picture.
    #[doc(hidden)]
    pub fn demonstrate(&mut self, show: &str, window: &mut Window, cx: &mut Context<Self>) {
        match show {
            "add" => self.show_add(cx),
            "form" => self.start_add(None, window, cx),
            "skills" => self.show(Tab::Skills, cx),
            // The server list arrives a moment later.
            "server" => {
                self.mcp.open = Some("tracker".into());
                cx.notify();
            }
            _ => {}
        }
    }

    /// The left side: which list, a search over it, and the list.
    fn list_side(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let (query, loading, list) = match self.tab {
            Tab::Mcp => (self.mcp.query.clone(), self.mcp.loading, self.servers_list(cx)),
            Tab::Skills => (self.skills.query.clone(), self.skills.loading, self.skills_list(cx)),
        };
        let mcp = self.tab == Tab::Mcp;
        let page = cx.entity();
        let which = ui::segmented(
            "plugins-list",
            "What is listed",
            [("mcp", "MCP servers"), ("skills", "Skills")],
            if mcp { "mcp" } else { "skills" },
        )
        .on_change(move |value, _, cx| {
            let tab = if value.as_ref() == "mcp" { Tab::Mcp } else { Tab::Skills };
            page.update(cx, |page, cx| page.show(tab, cx));
        });
        let t = theme::get(cx);
        let refresh = ui::icon_button(
            "refresh",
            ui::Name::Retry,
            if mcp { "Read the servers again" } else { "Read the skills again" },
            t.control.sm,
            cx,
        )
        .loading(loading)
        .on_click(cx.listener(|this, _, _, cx| match this.tab {
            Tab::Mcp => this.load_servers(true, cx),
            Tab::Skills => this.load_skills(cx),
        }));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(theme::RAIL_MAX_WIDTH)
            .h_full()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(t.space.s2h)
                    .px(t.space.s3)
                    .pt(t.space.s3)
                    .pb(t.space.s2)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space.s2)
                            .child(div().flex_1().text_role(Role::AppName, cx).child("Plugins"))
                            .child(refresh),
                    )
                    .child(div().flex().child(which))
                    .child(parts::search_box(&query)),
            )
            .child(
                div().flex().flex_col().flex_1().min_h_0().child(ui::scroll_list(
                    if mcp { "servers-list" } else { "skills-list" },
                    div()
                        .flex()
                        .flex_col()
                        .h_full()
                        .gap(t.space.s3)
                        .px(t.space.s2)
                        .pb(t.space.s3)
                        .children(list),
                )),
            )
            .when(mcp, |side| {
                side.child(
                    div()
                        .flex()
                        .flex_none()
                        .p(t.space.s3)
                        .border_t(theme::stroke::HAIRLINE)
                        .border_color(t.color.border)
                        .child(
                            ui::button("add-server", "Add server", ui::ButtonKind::Secondary, cx)
                                .w_full()
                                .icon(ui::menu::icon(ui::Name::Plus))
                                .on_click(cx.listener(|this, _, _, cx| this.show_add(cx))),
                        ),
                )
            })
    }

    /// The band over the right side: the chosen one's name, its state, and what
    /// can be done with it.
    fn header(
        title: SharedString,
        words: String,
        controls: Option<AnyElement>,
        width: Pixels,
        cx: &App,
    ) -> Div {
        let t = theme::get(cx);
        // On the same edges as what is under it.
        let inside = div()
            .debug_selector(|| "sheet-head".into())
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space.s3)
            .w_full()
            .max_w(width)
            .mx_auto()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(theme::MENU_WIDTH * 0.6)
                    .child(
                        div()
                            .id("sheet-title")
                            .truncate()
                            .text_role(Role::Title, cx)
                            .tooltip(ui::tooltip(title.clone()))
                            .child(title),
                    )
                    .child(parts::note(words, cx)),
            )
            .children(controls);
        div()
            .flex_none()
            .px(t.space.s5)
            .py(t.space.s3)
            .border_b(theme::stroke::HAIRLINE)
            .border_color(t.color.border)
            .child(inside)
    }
}

impl Render for PluginsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = self.list_side(cx).into_any_element();
        let sheet = match self.tab {
            Tab::Mcp => self.server_sheet(window, cx),
            Tab::Skills => self.skill_sheet(window, cx),
        };
        let wide = window.viewport_size().width >= theme::WINDOW_WIDTH;
        // Under the header, where scrolling cannot take it away.
        let band = self.look_only.clone().map(|why| {
            let t = theme::get(cx);
            div()
                .debug_selector(|| "plugins-look-only".into())
                .flex_none()
                .px(t.space.s5)
                .py(t.space.s2)
                .border_b(theme::stroke::HAIRLINE)
                .border_color(t.color.border)
                .text_role(Role::Help, cx)
                .text_color(t.color.warning)
                .child(why)
        });
        let width = sheet.width;
        let header = Self::header(sheet.title, sheet.words, sheet.controls, width, cx);
        let t = theme::get(cx);
        let column = |blocks: Vec<AnyElement>| div().flex().flex_col().gap(t.space.s6).children(blocks);
        let beside = !sheet.side.is_empty();
        let body = div()
            .flex()
            .w_full()
            .gap(t.space.s6)
            .when(!wide, |d| d.flex_col())
            .when(wide, |d| d.items_start())
            .child(column(sheet.main).when(wide, |d| d.flex_1()).min_w_0())
            .when(beside, |d| {
                d.child(column(sheet.side).flex_none().when(wide, |d| d.w(theme::RAIL_MAX_WIDTH)))
            });
        div()
            .size_full()
            .flex()
            .bg(t.color.rail)
            .text_color(t.color.text)
            .text_role(Role::Name, cx)
            .child(list)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .m(t.space.s2)
                    .ml_0()
                    .rounded(t.radius.lg)
                    .border(theme::stroke::HAIRLINE)
                    .border_color(t.color.border)
                    .bg(t.color.conversation)
                    .overflow_hidden()
                    .child(header)
                    .children(band)
                    .child(
                        div()
                            .id("plugins-content")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .child(
                                div()
                                    .px(t.space.s5)
                                    .py(t.space.s5)
                                    .child(
                                        div()
                                            .debug_selector(|| "sheet-body".into())
                                            .w_full()
                                            .max_w(width)
                                            .mx_auto()
                                            .child(body),
                                    ),
                            ),
                    ),
            )
    }
}
