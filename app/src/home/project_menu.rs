//! The project switcher's list (`components/panels/ProjectSwitcher.tsx`): a
//! filter that also takes a folder path, the projects, and "Add project…".

use std::path::Path;

use aurora_chat_model::Project;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::{
    div, prelude::FluentBuilder as _, AppContext as _, Context, Entity, EventEmitter,
    Focusable as _, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    Window,
};

use super::typed_path::{path_key, short_parent, typed_folder_path};

#[derive(Debug, PartialEq)]
pub enum ProjectMenuEvent {
    Chosen(String),
    /// A folder that was typed and is there.
    AddPath(String),
    /// "Add project…": pick a folder.
    AddFolder,
    Closed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// The typed folder, offered first.
    NewPath(String),
    /// The typed path is not a folder here, or is still being looked up.
    Note(&'static str),
    Project(Project),
    AddFolder,
}

/// What the list shows for what is typed. `found` is the last lookup's answer
/// and the path it was for.
pub fn rows(projects: &[Project], typed: &str, found: Option<&(String, bool)>) -> Vec<Row> {
    let query = path_key(typed);
    let listed: Vec<Row> = projects
        .iter()
        .filter(|p| query.is_empty() || path_key(&p.root).contains(&query))
        .cloned()
        .map(Row::Project)
        .collect();
    let new = typed_folder_path(typed)
        .filter(|path| !projects.iter().any(|p| path_key(&p.root) == path_key(path)));
    let mut out = Vec::new();
    if let Some(path) = new {
        out.push(match found {
            Some((of, true)) if *of == path => Row::NewPath(path),
            Some((of, false)) if *of == path => Row::Note("No folder at this path"),
            _ => Row::Note("Looking for this folder…"),
        });
    }
    out.extend(listed);
    out.push(Row::AddFolder);
    out
}

pub struct ProjectMenu {
    projects: Vec<Project>,
    current: String,
    filter: Entity<ui::InputState>,
    found: Option<(String, bool)>,
    lookup: Option<Task<()>>,
    at: usize,
    scroll: ScrollHandle,
    _subscription: Subscription,
}

impl EventEmitter<ProjectMenuEvent> for ProjectMenu {}

impl ProjectMenu {
    pub fn new(
        projects: Vec<Project>,
        current: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| {
            ui::InputState::new(window, cx).placeholder("Filter, or paste a folder path")
        });
        let subscription = cx.subscribe(&filter, |this, _, event: &ui::InputEvent, cx| match event {
            ui::InputEvent::Change => this.typed(cx),
            ui::InputEvent::PressEnter { .. } => this.choose(this.at, cx),
            _ => {}
        });
        filter.focus_handle(cx).focus(window, cx);
        let at = projects.iter().position(|p| p.root == current).unwrap_or(0);
        Self {
            projects,
            current,
            filter,
            found: None,
            lookup: None,
            at,
            scroll: ScrollHandle::new(),
            _subscription: subscription,
        }
    }

    /// Whether typing goes into its filter.
    pub fn has_keyboard(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.filter.focus_handle(cx).is_focused(window)
    }

    fn rows(&self, cx: &gpui_kit::App) -> Vec<Row> {
        rows(&self.projects, &self.filter.read(cx).value(), self.found.as_ref())
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        self.at = 0;
        self.scroll.set_offset(Default::default());
        cx.notify();
        let Some(path) = typed_folder_path(&self.filter.read(cx).value()) else {
            self.lookup = None;
            return;
        };
        let wait = cx.background_executor().timer(theme::motion::SLOW);
        let looked = path.clone();
        let there = cx.background_executor().spawn(async move {
            wait.await;
            Path::new(&looked).is_dir()
        });
        // Replacing the task drops the lookup of an older path.
        self.lookup = Some(cx.spawn(async move |this, cx| {
            let there = there.await;
            // Fails only when the list is closed.
            let _ = this.update(cx, |this, cx| {
                this.found = Some((path, there));
                cx.notify();
            });
        }));
    }

    fn choose(&mut self, at: usize, cx: &mut Context<Self>) {
        match self.rows(cx).get(at) {
            Some(Row::Project(project)) => cx.emit(ProjectMenuEvent::Chosen(project.root.clone())),
            Some(Row::NewPath(path)) => cx.emit(ProjectMenuEvent::AddPath(path.clone())),
            Some(Row::AddFolder) => cx.emit(ProjectMenuEvent::AddFolder),
            Some(Row::Note(_)) | None => {}
        }
    }

    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let count = self.rows(cx).len();
        match event.keystroke.key.as_str() {
            "escape" => cx.emit(ProjectMenuEvent::Closed),
            "down" => self.at = (self.at + 1) % count,
            "up" => self.at = (self.at + count - 1) % count,
            _ => return,
        }
        cx.stop_propagation();
        self.scroll.scroll_to_item(self.at);
        cx.notify();
    }
}

impl Render for ProjectMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows(cx);
        let t = theme::get(cx);
        let (color, space, radius, control) = (t.color, t.space, t.radius, t.control);
        let mut list = div()
            .id("project-rows")
            .debug_selector(|| "project-rows".to_string())
            .flex()
            .flex_col()
            .max_h(theme::MENU_WIDTH * 1.25)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(space.s1);
        for (at, row) in rows.iter().enumerate() {
            let chosen = at == self.at;
            let (icon, title, quiet) = match row {
                Row::NewPath(path) => {
                    let name = crate::session::project_at(path).name;
                    (ui::Name::Plus, format!("Add {name}"), path.clone())
                }
                Row::Note(words) => (ui::Name::Alert, words.to_string(), String::new()),
                Row::Project(p) => {
                    let icon = if p.root == self.current {
                        ui::Name::Check
                    } else {
                        ui::Name::Folder
                    };
                    (icon, p.name.clone(), short_parent(&p.root))
                }
                Row::AddFolder => (ui::Name::Plus, "Add project…".to_string(), String::new()),
            };
            let clickable = !matches!(row, Row::Note(_));
            list = list.child(
                div()
                    .id(SharedString::from(format!("project-{at}")))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(space.s2)
                    .h(control.lg.height)
                    .pl(space.s2)
                    // Room for the scrollbar, which lies over the list.
                    .pr(space.s3)
                    .rounded(radius.md)
                    .when(!clickable, |row| row.text_color(color.text_muted))
                    .when(clickable && chosen, |row| row.bg(color.selected))
                    .when(clickable, |row| {
                        row.on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if this.at != at {
                                this.at = at;
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| this.choose(at, cx)))
                        .active(move |row| row.bg(color.press))
                    })
                    .tooltip(ui::tooltip(if quiet.is_empty() {
                        title.clone()
                    } else {
                        format!("{title} · {quiet}")
                    }))
                    .child(ui::icon(icon).size(theme::icon::MD))
                    .child(div().flex_none().max_w(theme::MENU_WIDTH).truncate().child(title))
                    .child(
                        div()
                            .debug_selector(move || format!("project-quiet-{at}"))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_right()
                            .text_role(Role::Quiet, cx)
                            .text_color(color.text_subtle)
                            .child(quiet),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .occlude()
            .w(theme::MENU_WIDTH * 1.75)
            .rounded(radius.lg)
            .border(theme::stroke::HAIRLINE)
            .border_color(color.border_strong)
            .bg(color.popover)
            .shadow(t.shadow.menu.clone())
            .text_role(Role::Name, cx)
            .capture_key_down(cx.listener(|this, event, _, cx| this.key(event, cx)))
            .child(div().p(space.s2).child(ui::search(&self.filter).full()))
            // The shared bar: there only when there is more, and adds no length.
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .child(list)
                    .child(ui::scroll_bars("project-bar", &self.scroll)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::component::Root;
    use gpui_kit::{px, size, TestAppContext, VisualTestContext};

    fn open(
        cx: &mut TestAppContext,
        count: usize,
        spacing: theme::Density,
    ) -> (Entity<ProjectMenu>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        cx.update(|cx| {
            theme::init(cx, theme::Appearance::Dark);
            let mut settings = theme::get(cx).settings.clone();
            settings.spacing = spacing;
            theme::apply(cx, &settings);
        });
        let listed: Vec<Project> = (0..count)
            .map(|i| Project {
                root: format!("E:\\VOID-EDITOR\\project-{i}"),
                name: format!("project-{i}"),
            })
            .collect();
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let menu = cx.new(|cx| ProjectMenu::new(listed, String::new(), window, cx));
            made = Some(menu.clone());
            Root::new(menu, window, cx)
        });
        cx.simulate_resize(size(px(900.), px(700.))); // theme-exempt: test viewport size
        cx.run_until_parked();
        (made.expect("made"), cx)
    }

    /// The path ends clear of the strip the scrollbar is drawn in.
    fn path_is_clear_of_the_bar(cx: &mut VisualTestContext) {
        let room = cx.update(|_, cx| {
            let space = theme::get(cx).space;
            // The bar's thumb with its two edges, and air before it.
            space.s1h + space.half * 2. + space.s1
        });
        let rows = cx.debug_bounds("project-rows").expect("the list");
        let path = cx.debug_bounds("project-quiet-0").expect("the folder");
        assert!(path.right() <= rows.right() - room, "{path:?} {rows:?} {room:?}");
    }

    #[gpui_kit::test]
    fn a_list_that_fits_has_nothing_to_scroll(cx: &mut TestAppContext) {
        let (menu, cx) = open(cx, 1, theme::Density::Compact);
        assert_eq!(menu.read_with(cx, |menu, _| menu.scroll.max_offset().y), px(0.));
        path_is_clear_of_the_bar(cx);
    }

    #[gpui_kit::test]
    fn a_long_list_scrolls_and_its_bar_lies_on_no_text(cx: &mut TestAppContext) {
        let (menu, cx) = open(cx, 30, theme::Density::Normal);
        assert!(menu.read_with(cx, |menu, _| menu.scroll.max_offset().y) > px(0.));
        path_is_clear_of_the_bar(cx);
    }

    fn projects() -> Vec<Project> {
        vec![
            Project { root: "E:\\work\\alpha".into(), name: "alpha".into() },
            Project { root: "E:\\work\\beta".into(), name: "beta".into() },
        ]
    }

    #[test]
    fn a_word_filters_and_add_stays_last() {
        let shown = rows(&projects(), "BET", None);
        assert!(matches!(&shown[0], Row::Project(p) if p.name == "beta"));
        assert_eq!(shown[1], Row::AddFolder);
        assert_eq!(shown.len(), 2);
    }

    #[test]
    fn a_new_folder_is_offered_first_only_once_it_is_found() {
        let path = "E:\\work\\gamma".to_string();
        assert_eq!(rows(&projects(), "e:/work/gamma", None)[0], Row::Note("Looking for this folder…"));
        let found = (path.clone(), true);
        assert_eq!(rows(&projects(), "e:/work/gamma", Some(&found))[0], Row::NewPath(path.clone()));
        let missing = (path, false);
        assert_eq!(rows(&projects(), "e:/work/gamma", Some(&missing))[0], Row::Note("No folder at this path"));
        // A listed project typed as a path is not offered again.
        assert!(matches!(rows(&projects(), "e:/work/alpha", None)[0], Row::Project(_)));
    }
}
