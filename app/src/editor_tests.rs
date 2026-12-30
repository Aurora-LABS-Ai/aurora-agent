//! Opening and looking at a file never writes it, whatever the auto save
//! setting says. The file is a made-up one in a temporary folder.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use aurora_editor::{PanelEditor, WithDisk};
use aurora_host::{async_trait, FakeHost, Host};
use aurora_panels::{Dock, Registry, Surface};
use gpui_kit::component::Root;
use gpui_kit::{px, size, AppContext as _, TestAppContext};
use serde_json::{json, Value};

/// Every command the editor or the panel asks for, by name.
struct Recording {
    inner: WithDisk,
    asked: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Host for Recording {
    async fn call(&self, command: &str, args: Value) -> Result<Value, String> {
        self.asked.lock().expect("asked").push(command.to_string());
        self.inner.call(command, args).await
    }

    fn events(&self, name: &str) -> async_channel::Receiver<Value> {
        self.inner.events(name)
    }
}

#[gpui_kit::test]
fn looking_saves_nothing_with_auto_save_after_a_delay(cx: &mut TestAppContext) {
    look_at_a_file(cx, "afterDelay", "");
}

/// The other tests mean something only if a save would be seen: typing with
/// auto save on does write.
#[gpui_kit::test]
fn typing_with_auto_save_on_is_seen_as_a_save(cx: &mut TestAppContext) {
    look_at_a_file(cx, "afterDelay", "typed");
}

#[gpui_kit::test]
fn looking_saves_nothing_with_auto_save_on_leaving_the_tab(cx: &mut TestAppContext) {
    look_at_a_file(cx, "onFocusChange", "");
}

#[gpui_kit::test]
fn looking_saves_nothing_with_auto_save_on_leaving_the_window(cx: &mut TestAppContext) {
    look_at_a_file(cx, "onWindowChange", "");
}

/// One app per setting: the editor keeps one store of open files per app.
fn look_at_a_file(cx: &mut TestAppContext, setting: &str, typed: &str) {
    let folder = std::env::temp_dir()
        .join(format!("aurora-window-look-{}-{setting}-{}", std::process::id(), typed.len()));
    std::fs::create_dir_all(&folder).expect("folder");
    // Mixed line ends and no last newline: what a careless save would change.
    let bytes = b"one\r\ntwo\nthree\tx";
    let file = folder.join("notes.txt");
    std::fs::write(&file, bytes).expect("file");
    let before = std::fs::metadata(&file).expect("stat").modified().expect("time");

    cx.update(|cx| {
        gpui_kit::init(cx);
        aurora_editor::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
    });
    let fake = Arc::new(FakeHost::new());
    fake.answer("get_app_settings", json!({ "autoSave": setting, "autoSaveDelay": 1 }));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let host: Arc<dyn Host> = Arc::new(Recording {
        inner: WithDisk(fake),
        asked: asked.clone(),
    });
    let editor = PanelEditor::new(host.clone());
    let mut made = None;
    let (_, window) = cx.add_window_view(|window, cx| {
        let dock = cx.new(|cx| {
            let registry = Registry::default().with_editor(editor.clone());
            Dock::new(host.clone(), registry, Surface::Build, cx)
        });
        editor.attach(&dock, window, cx);
        made = Some(dock.clone());
        Root::new(dock, window, cx)
    });
    let dock = made.expect("dock");
    window.simulate_resize(size(px(900.), px(700.)));
    let path = file.to_string_lossy().into_owned();
    let opened = window.update(|window, cx| {
        dock.update(cx, |dock, cx| dock.open_file(&path, 1, 1, window, cx))
    });
    assert!(opened);
    window.run_until_parked();
    if !typed.is_empty() {
        window.simulate_input(typed);
        window.run_until_parked();
    }
    window.executor().advance_clock(Duration::from_secs(60));
    window.run_until_parked();
    // Leaving the window and closing the tab are the other two chances.
    window.deactivate_window();
    window.run_until_parked();
    window.update(|window, cx| {
        dock.update(cx, |dock, cx| {
            let tab = dock.active().expect("the file's tab");
            dock.close(tab, window, cx);
        })
    });
    window.run_until_parked();

    let asked = asked.lock().expect("asked").clone();
    assert!(asked.iter().any(|c| c == "editor_read_file"), "{setting}: it was read {asked:?}");
    let wrote = asked.iter().any(|c| c == "editor_write_file");
    if typed.is_empty() {
        assert!(!wrote, "{setting}: {asked:?}");
        assert_eq!(std::fs::read(&file).expect("read"), bytes);
        let after = std::fs::metadata(&file).expect("stat").modified().expect("time");
        assert_eq!(before, after, "the file was not touched");
    } else {
        assert!(wrote, "{setting}: {asked:?}");
    }
    std::fs::remove_dir_all(&folder).expect("cleanup");
}

/// Settings changed while files are open: they follow without a restart.
#[gpui_kit::test]
fn open_files_follow_a_changed_auto_save(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        aurora_editor::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
    });
    let fake = Arc::new(FakeHost::new());
    fake.answer("get_app_settings", json!({ "autoSave": "off" }));
    let host: Arc<dyn Host> = fake.clone();
    let mut made = None;
    let (_, window) = cx.add_window_view(|window, cx| {
        made = Some(aurora_editor::editors(&host, window, cx));
        gpui_kit::Empty
    });
    let editors = made.expect("the store");
    window.run_until_parked();
    let mode = |window: &mut gpui_kit::VisualTestContext| editors.read_with(window, |e, _| e.auto_save);
    assert_eq!(mode(window), aurora_editor::AutoSave::Off);
    fake.answer("get_app_settings", json!({ "autoSave": "afterDelay", "autoSaveDelay": 1000 }));
    let shared = window.update(|_, cx| aurora_editor::Editors::shared(cx)).expect("shared");
    shared.update(window, |editors, cx| editors.read_auto_save(cx));
    window.run_until_parked();
    assert_eq!(mode(window), aurora_editor::AutoSave::AfterDelay(Duration::from_secs(1)));
}
