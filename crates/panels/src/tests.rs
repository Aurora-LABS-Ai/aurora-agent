use super::{Kind::*, Layout, Mount, Registry, Snapshot, Surface, Tab};
use std::sync::Arc;

#[test]
fn launcher_replaces_in_place_and_consumes_duplicate() {
    let mut tabs = Layout::new(Surface::Build);
    tabs.show();
    tabs.show();
    assert_eq!(tabs.entries.len(), 1);
    let initial = tabs.active();
    assert!(tabs.insert(Tab::panel(Files), initial));
    let files = tabs.active();
    assert_ne!(initial, files);
    assert!(!tabs.insert(Tab::panel(Review), initial)); // stale launcher event
    tabs.insert(Tab::panel(New), None);
    assert!(tabs.insert(Tab::panel(Files), tabs.active()));
    assert_eq!(tabs.active(), files);
    assert_eq!(tabs.entries.len(), 1);
    assert!(!tabs.insert(Tab::panel(File), None));
    assert!(!Registry::default().supports(Terminal));
}

#[test]
fn reorder_navigation_and_close_neighbor() {
    let mut tabs = Layout::new(Surface::Build);
    for k in [Files, Review, Terminal] { tabs.insert(Tab::panel(k), None); }
    let ids: Vec<_> = tabs.visible().map(|e| e.0).collect();
    assert!(tabs.navigate("right", false));
    assert_eq!(tabs.active(), Some(ids[0]));
    tabs.navigate("left", false);
    assert_eq!(tabs.active(), Some(ids[2]));
    tabs.navigate("home", true);
    assert_eq!(tabs.entries[0].0, ids[2]);
    tabs.navigate("end", false);
    assert_eq!(tabs.active(), Some(ids[1]));
    tabs.close(ids[1]);
    assert_eq!(tabs.active(), Some(ids[0]));
    tabs.close(ids[2]);
    assert_eq!(tabs.active(), Some(ids[0]));
    tabs.close(ids[0]);
    assert!(!tabs.open);
}

#[test]
fn surface_switch_and_last_visible_close_keep_hidden_routes() {
    let mut tabs = Layout::new(Surface::Build);
    tabs.insert(Tab::panel(Agents), None);
    let first = tabs.active();
    tabs.surface = Surface::Chat;
    tabs.show();
    assert_eq!(tabs.visible().count(), 1);
    assert!(!tabs.insert(Tab::panel(Files), None));
    let new = tabs.active().unwrap();
    tabs.close(new);
    assert!(!tabs.open);
    tabs.surface = Surface::Build;
    tabs.show();
    assert_eq!(tabs.active(), first);
}

#[test]
fn memory_opens_and_shows_in_a_project_chat_too() {
    let mut tabs = Layout::new(Surface::Build);
    tabs.insert(Tab::panel(Files), None);
    // What the rail's Memory button asks for.
    assert!(tabs.insert(Tab::panel(Memory), None));
    let memory = tabs.active().unwrap();
    assert!(tabs.open && tabs.visible().any(|e| e.0 == memory));
    // And it stays the shown tab across the switch to Aurora Chat and back.
    tabs.surface = Surface::Chat;
    tabs.show();
    assert_eq!(tabs.active(), Some(memory));
    tabs.surface = Surface::Build;
    tabs.show();
    assert_eq!(tabs.active(), Some(memory));
}

#[test]
fn restore_skips_files_and_unregistered_tabs_and_repairs_selection() {
    let mut a = Layout::new(Surface::Build);
    a.insert(Tab { key: "fake.rs".into(), ..Tab::panel(File) }, None);
    a.insert(Tab::panel(Phone), None);
    a.insert(Tab::panel(Review), None);
    a.insert(Tab::panel(Canvas), None);
    a.expanded = true;
    let bytes = serde_json::to_vec(&a.snapshot()).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("fake.rs"));
    let saved: Snapshot = serde_json::from_slice(&bytes).unwrap();
    let mut b = Layout::new(Surface::Build);
    b.restore(saved, |k| k != Phone);
    assert!(!b.open && !b.expanded);
    b.show();
    assert_eq!(b.entries.len(), 2);
    assert_eq!(b.active(), Some(b.entries[1].0));
    b.restore(a.snapshot(), |k| k == Review);
    b.show();
    assert_eq!(b.active(), Some(b.entries[0].0));
}

#[test]
fn frame_drops_large_payload_and_subscription_on_switch_hide_and_close() {
    struct Body {
        output: Arc<Vec<u8>>,
        _subscription: Arc<()>,
    }
    let mut tabs = Layout::new(Surface::Build);
    let mut mount = Mount::empty();
    let listener = Arc::new(());
    let baseline = serde_json::to_vec(&tabs.snapshot()).unwrap();
    let create = |_| {
        assert_eq!(Arc::strong_count(&listener), 1, "old listener still live");
        Body { output: Arc::new(vec![42; 1024 * 1024]), _subscription: listener.clone() }
    };
    for i in 0..512 {
        tabs.show();
        let id = tabs.active().unwrap();
        mount.sync(tabs.active(), create);
        let body = mount.current().unwrap();
        assert_eq!(Arc::strong_count(&body.output), 1);
        let previous = Arc::downgrade(&body.output);
        mount.sync(tabs.active(), |_| panic!("same tab was remounted"));
        tabs.insert(Tab { key: format!("synthetic-{i}"), ..Tab::panel(File) }, None);
        let file = tabs.active().unwrap();
        mount.sync(tabs.active(), create);
        assert!(previous.upgrade().is_none());
        let previous = Arc::downgrade(&mount.current().unwrap().output);
        tabs.hide();
        mount.sync(tabs.active(), create);
        assert!(previous.upgrade().is_none());
        tabs.show();
        mount.sync(tabs.active(), create);
        let previous = Arc::downgrade(&mount.current().unwrap().output);
        tabs.close(file);
        mount.sync(tabs.active(), create);
        assert!(previous.upgrade().is_none());
        tabs.close(id);
        mount.sync(tabs.active(), create);
        assert_eq!(Arc::strong_count(&listener), 1);
        assert_eq!(tabs.entries.capacity(), 0);
        assert_eq!(serde_json::to_vec(&tabs.snapshot()).unwrap(), baseline);
    }
}
