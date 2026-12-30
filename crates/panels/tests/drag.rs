//! A Files row dragged out of the panel arrives as its path, which is what the
//! message box takes (`composer::drop_rows`), and the drag opens no tab.
#[path = "../examples/support/files.rs"]
mod data;

use aurora_host::FakeHost;
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::Root;
// Named one by one: `gpui_kit::*` has a `test` of its own.
use gpui_kit::{
    div, size, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, Modifiers,
    MouseButton, ParentElement as _, Render, Styled as _, TestAppContext, Window,
};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

type Dropped = Rc<RefCell<Vec<PathBuf>>>;

/// The panel with a stand-in for the message box under it.
struct Window_ {
    dock: Entity<Dock>,
    dropped: Dropped,
}

impl Render for Window_ {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let dropped = self.dropped.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().child(self.dock.clone()))
            .child(
                div()
                    .debug_selector(|| "message-box".into())
                    .w_full()
                    .h(theme::MENU_WIDTH * 0.25)
                    .on_drop(move |paths: &ui::DragPaths, _, _| {
                        dropped.borrow_mut().extend(paths.paths.iter().cloned())
                    }),
            )
    }
}

#[gpui_kit::test]
fn a_file_row_dragged_to_the_message_box_brings_its_path(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    data::register(&host, 5);
    let dropped: Dropped = Rc::default();
    let made = Rc::new(RefCell::new(None));
    let (slot, seen) = (made.clone(), dropped.clone());
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let registry = Registry::default().with_files(data::ROOT);
        let dock = cx.new(|cx| Dock::new(host, registry, Surface::Build, cx));
        dock.update(cx, |dock, cx| dock.open(Tab::panel(Kind::Files), window, cx));
        *slot.borrow_mut() = Some(dock.clone());
        let view = cx.new(|_| Window_ {
            dock,
            dropped: seen,
        });
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    let from = cx.debug_bounds("file-4").expect("a row").center();
    let to = cx.debug_bounds("message-box").unwrap().center();
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let got = dropped.borrow();
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].starts_with(data::ROOT), "{got:?}");
    let dock = made.borrow().clone().unwrap();
    assert_eq!(cx.update(|_, cx| dock.read(cx).tabs().count()), 1);
}
