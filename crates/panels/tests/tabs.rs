//! The file-tab hook: one tab per file, the place asked for, hide and show
//! without moving, and the question before unsaved work is lost.
use aurora_host::FakeHost;
use aurora_panels::{CloseTab, Dock, FileEditor, Kind, Registry, Surface, Tab};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::{
    size, AnyView, App, AppContext as _, EmptyView, Entity, TestAppContext, VisualTestContext,
    Window,
};
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[derive(Default)]
struct Editor {
    log: RefCell<Vec<String>>,
    /// Set to take over the close question, as an editor with "Save" does.
    holds: std::cell::Cell<bool>,
    then: RefCell<Option<CloseTab>>,
}

impl FileEditor for Editor {
    fn open(
        &self,
        path: &str,
        line: usize,
        column: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> AnyView {
        self.log
            .borrow_mut()
            .push(format!("open {path} {line}:{column}"));
        cx.new(|_| EmptyView).into()
    }
    fn view(&self, path: &str, _: &mut Window, cx: &mut App) -> AnyView {
        self.log.borrow_mut().push(format!("view {path}"));
        cx.new(|_| EmptyView).into()
    }
    fn reveal(&self, path: &str, line: usize, column: usize, _: &mut Window, _: &mut App) {
        self.log
            .borrow_mut()
            .push(format!("reveal {path} {line}:{column}"));
    }
    fn closed(&self, path: &str, _: &mut App) {
        self.log.borrow_mut().push(format!("closed {path}"));
    }
    fn request_close(
        &self,
        path: &str,
        dirty: bool,
        window: &mut Window,
        cx: &mut App,
        then: CloseTab,
    ) {
        self.log
            .borrow_mut()
            .push(format!("asked {path} dirty={dirty}"));
        if self.holds.get() {
            *self.then.borrow_mut() = Some(then);
        } else {
            then(window, cx);
        }
    }
}

fn setup(cx: &mut TestAppContext) -> (Rc<Editor>, Entity<Dock>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let editor = Rc::new(Editor::default());
    let seen = editor.clone();
    let (dock, cx) = cx.add_window_view(move |_, cx| {
        Dock::new(
            Arc::new(FakeHost::new()),
            Registry::default().with_editor(seen),
            Surface::Build,
            cx,
        )
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    (editor, dock, cx)
}

fn log(editor: &Editor) -> Vec<String> {
    editor.log.borrow_mut().drain(..).collect()
}

#[gpui_kit::test]
fn one_tab_per_file_and_no_jump_on_return(cx: &mut TestAppContext) {
    let (editor, dock, cx) = setup(cx);
    cx.update(|w, cx| dock.update(cx, |d, cx| assert!(d.open_file("C:\\p\\a.rs", 4, 2, w, cx))));
    cx.run_until_parked();
    assert_eq!(log(&editor), ["open C:\\p\\a.rs 4:2"]);
    // The same file spelled another way: the same tab, and only the place moves.
    cx.update(|w, cx| dock.update(cx, |d, cx| assert!(d.open_file("C:/p/a.rs", 9, 1, w, cx))));
    cx.run_until_parked();
    assert_eq!(log(&editor), ["reveal C:\\p\\a.rs 9:1"]);
    assert_eq!(cx.update(|_, cx| dock.read(cx).tabs().count()), 1);
    // Hidden and shown again: a fresh view, no place.
    cx.update(|w, cx| {
        dock.update(cx, |d, cx| {
            d.toggle(w, cx);
            d.toggle(w, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(log(&editor), ["view C:\\p\\a.rs"]);
    // Away to another tab and back.
    cx.update(|w, cx| {
        dock.update(cx, |d, cx| {
            let file = d.active().unwrap();
            d.open(Tab::panel(Kind::New), w, cx);
            d.select(file, w, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(log(&editor), ["view C:\\p\\a.rs"]);
}

#[gpui_kit::test]
fn closing_releases_and_an_editor_can_keep_the_tab(cx: &mut TestAppContext) {
    let (editor, dock, cx) = setup(cx);
    cx.update(|w, cx| {
        dock.update(cx, |d, cx| {
            d.open_file("C:\\p\\a.rs", 1, 1, w, cx);
            d.file_changed("c:/p/a.rs", "a.rs".into(), ui::Name::FileRead, true, cx);
            assert!(d.has_unsaved_files());
        })
    });
    cx.run_until_parked();
    log(&editor);
    editor.holds.set(true);
    cx.update(|w, cx| dock.update(cx, |d, cx| d.close(d.active().unwrap(), w, cx)));
    cx.run_until_parked();
    assert_eq!(log(&editor), ["asked C:\\p\\a.rs dirty=true"]);
    assert_eq!(cx.update(|_, cx| dock.read(cx).tabs().count()), 1);
    let then = editor.then.borrow_mut().take().unwrap();
    cx.update(|w, cx| then(w, cx));
    cx.run_until_parked();
    assert_eq!(log(&editor), ["closed C:\\p\\a.rs"]);
    cx.update(|_, cx| {
        assert_eq!(dock.read(cx).tabs().count(), 0);
        assert!(!dock.read(cx).has_unsaved_files());
    });
}

#[gpui_kit::test]
fn a_sub_agents_tab_shows_how_it_is_doing(cx: &mut gpui_kit::TestAppContext) {
    use aurora_panels::{Dock, Mark, Registry, Surface};
    use gpui_kit::AppContext as _;
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let host = std::sync::Arc::new(aurora_host::FakeHost::new());
    let source = host.clone();
    let dock = cx.update(|cx| {
        cx.new(|cx| Dock::new(source, Registry::default().with_agents("chat"), Surface::Build, cx))
    });
    let say = |event: serde_json::Value, cx: &mut gpui_kit::TestAppContext| {
        host.emit("agent_subagent", event);
        cx.run_until_parked();
        cx.update(|cx| dock.read(cx).marked("a1"))
    };
    let started = serde_json::json!({"type": "started", "agentId": "a1"});
    assert_eq!(say(started, cx), Some(Mark::Running));
    let failed = serde_json::json!({"type": "finished", "agentId": "a1", "status": "failed"});
    assert_eq!(say(failed, cx), Some(Mark::Failed));
    let done = serde_json::json!({"type": "finished", "agentId": "a1", "status": "completed"});
    assert_eq!(say(done, cx), Some(Mark::Done));
}

struct Side(String);
impl gpui_kit::Render for Side {
    fn render(&mut self, _: &mut gpui_kit::Window, _: &mut gpui_kit::Context<Self>) -> impl gpui_kit::IntoElement {
        gpui_kit::div()
    }
}

#[gpui_kit::test]
fn a_side_chat_is_drawn_by_the_window_and_carries_its_mark_and_name(cx: &mut gpui_kit::TestAppContext) {
    use aurora_panels::{Dock, Kind, Mark, Registry, Surface, Tab};
    use gpui_kit::AppContext as _;
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = asked.clone();
    let (dock, cx) = cx.add_window_view(move |window, cx| {
        let registry = Registry::default().with_chat_body(move |tab, _, cx| {
            seen.borrow_mut().push(tab.key.clone());
            cx.new(|_| Side(tab.key.clone())).into()
        });
        let mut dock = Dock::new(std::sync::Arc::new(aurora_host::FakeHost::new()), registry, Surface::Build, cx);
        let mut tab = Tab::panel(Kind::Chat);
        tab.key = "other".into();
        tab.title = "Old name".into();
        tab.surface = Some(Surface::Build);
        dock.open(tab, window, cx);
        dock
    });
    cx.run_until_parked();
    assert_eq!(*asked.borrow(), ["other"]);
    cx.update(|_, cx| {
        dock.update(cx, |d, cx| {
            d.set_chat_mark("other", Some(Mark::Done), cx);
            d.set_chat_title("other", "New name", cx);
        })
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        assert_eq!(dock.read(cx).marked("other"), Some(Mark::Done));
        assert!(dock.read(cx).tabs().any(|(_, t)| t.title == "New name"));
        dock.update(cx, |d, cx| d.set_chat_mark("other", None, cx));
        assert_eq!(dock.read(cx).marked("other"), None);
    });
}
