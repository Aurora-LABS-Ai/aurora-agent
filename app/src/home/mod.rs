//! The home screen: what a chat shows before its first message
//! (`components/conversation/EmptyState.tsx`): the wordmark, the project
//! switcher, the message box and four starter rows (written per project when
//! that is switched on, `written.rs`).

mod project_menu;
mod starters;
mod typed_path;
pub mod written;

use std::path::PathBuf;

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::component::{spinner::Spinner, Sizable as _};
use gpui_kit::{
    Pixels, ScrollHandle,
    deferred, div, prelude::FluentBuilder as _, px, AnyElement, AppContext as _, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window,
};

pub use project_menu::{ProjectMenu, ProjectMenuEvent};
pub use starters::Summary;

use crate::shell::Shell;

/// Rows under the box.
const ROWS: usize = 4;

/// The refresh button under written rows; a spinner while a set is written.
fn refresh_line(writing: bool, cx: &mut Context<Shell>) -> AnyElement {
    let size = theme::get(cx).control.md;
    let line = div().flex().justify_end().w_full();
    if writing {
        return line
            .debug_selector(|| "starters-writing".into())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(size.height)
                    .child(Spinner::new().small()),
            )
            .into_any_element();
    }
    line.child(
        div().debug_selector(|| "starters-refresh".into()).child(
            ui::icon_button(
                "starters-refresh",
                ui::Name::Retry,
                "Write new starters for this project",
                size,
                cx,
            )
            .on_click(cx.listener(|this, _, _, cx| this.refresh_starters(cx))),
        ),
    )
    .into_any_element()
}

/// What the home screen holds besides the message box.
#[derive(Default)]
pub struct Home {
    /// What the last look at a project folder found, and which folder.
    summary: Option<(String, Option<Summary>)>,
    scan: Option<Task<()>>,
    pub menu: Option<Entity<ProjectMenu>>,
    menu_events: Option<Subscription>,
    /// How wide the conversation is now: the wordmark is a share of it.
    pub width: Pixels,
    /// The window's height, for how much room the big word may have.
    pub height: Pixels,
    /// The big word, kept while this screen is shown: opening it again lets the
    /// light pass again.
    pub mark: Option<Entity<ui::Wordmark>>,
    /// The home column's place, and that of the cards over the message box.
    pub scroll: ScrollHandle,
    pub prompts_scroll: ScrollHandle,
    /// Starter rows written per project.
    pub written: written::Written,
}

impl Shell {
    /// The open chat has nothing in it yet and nothing is on its way.
    pub fn at_home(&self) -> bool {
        self.selected.as_ref().is_some_and(|id| {
            !self.sending
                && !self.running.contains_key(id)
                && self
                    .rail
                    .find(id)
                    .is_some_and(|(_, chat)| chat.updated_at.is_empty())
        })
    }

    /// Read the open project's folder once, for the starter rows' wording.
    pub fn look_at_project(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project_root() else {
            return;
        };
        if self.home.summary.as_ref().is_some_and(|(of, _)| *of == root) {
            return;
        }
        self.home.summary = Some((root.clone(), None));
        let folder = PathBuf::from(&root);
        let scan = cx.background_executor().spawn(async move { starters::scan(&folder) });
        self.home.scan = Some(cx.spawn(async move |this, cx| {
            let found = scan.await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                this.home.summary = Some((root, found));
                cx.notify();
            });
        }));
    }

    fn open_project_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let projects = self.rail.groups.iter().map(|g| g.project.clone()).collect();
        let current = self.project_root().unwrap_or_default();
        let menu = cx.new(|cx| ProjectMenu::new(projects, current, window, cx));
        self.home.menu_events = Some(cx.subscribe_in(
            &menu,
            window,
            |this, _, event: &ProjectMenuEvent, window, cx| {
                this.close_project_menu(window, cx);
                match event {
                    ProjectMenuEvent::Chosen(root) => {
                        if this.project_root().as_ref() != Some(root) {
                            this.new_chat(root, cx);
                        }
                    }
                    ProjectMenuEvent::AddPath(root) => this.open_folder(root.clone(), cx),
                    ProjectMenuEvent::AddFolder => this.add_project(window, cx),
                    ProjectMenuEvent::Closed => {}
                }
            },
        ));
        self.home.menu = Some(menu);
        cx.notify();
    }

    /// Its filter had the keyboard: the window takes it back, else no key
    /// would reach anything until the next click.
    pub fn close_project_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.home.menu.take() {
            if menu.read(cx).has_keyboard(window, cx) {
                window.focus(&self.focus, cx);
            }
        }
        self.home.menu_events = None;
        cx.notify();
    }

    /// The row above the message box that names the project and changes it.
    fn switcher(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let (color, space, radius, control) = (t.color, t.space, t.radius, t.control);
        let root = self.project_root();
        let name = self
            .project_name()
            .unwrap_or_else(|| "Choose a project".into());
        let parent = root.as_deref().map(typed_path::short_parent).unwrap_or_default();
        let open = self.home.menu.is_some();
        div()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .child(ui::floating_part(
                "project-menu",
                div()
                    .id("project-switcher")
                    .debug_selector(|| "project-switcher".into())
                    .flex()
                    .items_center()
                    .gap(space.s2)
                    .h(control.lg.height)
                    .px(space.s2h)
                    .rounded(radius.md)
                    .text_role(Role::Name, cx)
                    .text_color(color.text_muted)
                    .hover(move |s| s.bg(color.hover).text_color(color.text))
                    .active(move |s| s.bg(color.press).text_color(color.text))
                    .when(open, |s| s.bg(color.hover))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.home.menu.is_some() {
                            this.close_project_menu(window, cx);
                        } else {
                            this.open_project_menu(window, cx);
                        }
                    }))
                    .child(ui::icon(ui::Name::Folder).size(theme::icon::MD))
                    .child(div().text_color(color.text).child(name))
                    .child(div().text_color(color.text_subtle).child(parent))
                    .child(ui::icon(ui::Name::ChevronDown).size(theme::icon::SM)),
            ))
            .children(self.home.menu.clone().map(|menu| {
                let shell = cx.weak_entity();
                deferred(
                    ui::floating("project-menu", move |window, cx| {
                        if let Err(error) =
                            shell.update(cx, |shell, cx| shell.close_project_menu(window, cx))
                        {
                            eprintln!("the project list could not be closed: {error}");
                        }
                    })
                    .absolute()
                    .top(control.lg.height + space.s1)
                    .child(menu),
                )
                .with_priority(1)
            }))
    }

    fn starter_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let summary = self.home.summary.as_ref().and_then(|(of, found)| {
            found.as_ref().filter(|_| Some(of) == self.project_root().as_ref())
        });
        // Written rows first, then fixed ones not already said: always four.
        let (made, writing) = self.written_starters();
        let mut shown: Vec<(ui::Name, written::Row)> = made
            .iter()
            .take(ROWS)
            .map(|row| (written::icon(&row.kind), row.clone()))
            .collect();
        for fixed in starters::starters(summary) {
            let said = shown.iter().any(|(_, row)| row.title.eq_ignore_ascii_case(&fixed.title));
            if shown.len() < ROWS && !said {
                let row = written::Row {
                    title: fixed.title,
                    prompt: fixed.prompt,
                    ..Default::default()
                };
                shown.push((fixed.kind.icon(), row));
            }
        }
        let refresh = self.writes_starters().then(|| refresh_line(writing, cx));
        let t = theme::get(cx);
        let (color, space, radius, control) = (t.color, t.space, t.radius, t.control);
        shown
            .into_iter()
            .enumerate()
            .map(|(at, (icon, row))| {
                let (title, tip) = (row.title.clone(), row.title.clone());
                div()
                    .id(SharedString::from(format!("starter-{at}")))
                    .debug_selector(|| format!("starter-{at}"))
                    .tooltip(ui::tooltip(tip))
                    .flex()
                    .items_center()
                    .gap(space.s3)
                    .w_full()
                    .h(control.xl.height)
                    .px(space.s2h)
                    .rounded(radius.md)
                    .text_role(Role::Name, cx)
                    .text_color(color.text_muted)
                    .hover(move |s| s.bg(color.hover).text_color(color.text))
                    .active(move |s| s.bg(color.press).text_color(color.text))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick_starter(at, &row, window, cx)
                    }))
                    .child(ui::icon(icon).size(theme::icon::LG))
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .into_any_element()
            })
            .chain(refresh)
            .collect()
    }

    /// The centred column: `above_box` is what waits on the person (errors,
    /// approvals) and sits right over the message box.
    pub fn home_column(
        &mut self,
        above_box: Vec<AnyElement>,
        under_box: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Aurora Chat has no project: no switcher, its own four rows.
        let (switcher, rows) = if self.chat_surface() {
            (None, self.chat_starter_rows(cx))
        } else {
            self.look_at_project(cx);
            (
                Some(self.switcher(cx).into_any_element()),
                self.starter_rows(cx),
            )
        };
        // Never wider than its column, so that it cannot break onto two lines
        // and push the message box away.
        let t = theme::get(cx);
        // The sheet's gutter and the column's own padding are not the column.
        let column = self.home.width - (t.space.s2 + t.space.s5) * 2.;
        // On a low window the big word gives way first, then the air under the
        // column, so that the box and the starter rows stay in view. Around the
        // word: the title bar, the sheet and its header, the switcher, the box
        // (about three tall rows), four starters and the gaps.
        let below = theme::TITLEBAR_HEIGHT * 2.
            + t.space.s2 * 2.
            + t.control.lg.height * 2.
            + t.control.xl.height * 7.
            + t.space.s3 * 4.
            // The refresh line under written rows.
            + if self.writes_starters() { t.control.md.height } else { px(0.) }
            // And the lines waiting over the box.
            + t.control.lg.height * (above_box.len() + usize::from(under_box.is_some())) as f32;
        // The word's box is taller than its letters.
        let room = (self.home.height - below) / theme::LINE_TIGHT;
        let wordmark = (column * theme::WORDMARK_SHARE)
            .min(theme::WORDMARK_MAX)
            .min(room);
        // Smaller than a tall row it is no longer a mark: left out.
        let show_wordmark = wordmark >= t.control.xl.height;
        if show_wordmark && self.home.mark.is_none() {
            self.home.mark = Some(cx.new(ui::Wordmark::new));
        }
        let mark = self.home.mark.clone().filter(|_| show_wordmark);
        let t = theme::get(cx);
        let spare = (room - if show_wordmark { wordmark } else { wordmark * 0. }) * theme::LINE_TIGHT;
        let under = spare.max(t.space.s2).min(theme::TITLEBAR_HEIGHT * 3.);
        let scrolled = div()
            .id("home")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.home.scroll)
            .flex()
            .flex_col()
            .items_center()
            .px(t.space.s5)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .w_full()
                    .max_w(theme::COLUMN_WIDTH)
                    .gap(t.space.s3)
                    // Above true centre, as today.
                    .my_auto()
                    .pb(under)
                    .children(mark.map(|mark| {
                        div()
                            .debug_selector(|| "wordmark".into())
                            .font_family(t.display_font.clone())
                            .text_size(wordmark)
                            .whitespace_nowrap()
                            .font_weight(theme::WEIGHT_BOLD)
                            .line_height(gpui_kit::relative(theme::LINE_TIGHT))
                            .text_color(t.color.border_strong)
                            .child(mark)
                    }))
                    .children(switcher)
                    .children(above_box)
                    .child(self.composer.clone())
                    .children(under_box)
                    .child(div().flex().flex_col().w_full().children(rows)),
            );
        // The bar is over the column, not in it, so it stays while it scrolls.
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(scrolled)
            .child(ui::scroll_bars("home-bar", &self.home.scroll))
            .into_any_element()
    }
}
