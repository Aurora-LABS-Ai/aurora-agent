#[path="../examples/support/files.rs"] mod data;
use aurora_host::FakeHost;
use aurora_panels::{Dock,Kind,Registry,Surface,Tab};
use aurora_theme as theme;
use gpui_kit::{TestAppContext,Modifiers,MouseButton,ScrollEvent,ScrollDelta,AppContext as _,point,size};
use serde_json::json;
use std::{rc::Rc,sync::Arc,time::Instant};

#[gpui_kit::test]
fn lazy_tree_scroll_filter_and_editor(cx:&mut TestAppContext){
    cx.update(gpui_kit::init);cx.update(|cx|theme::init(cx,theme::Appearance::Dark));
    let editor=Rc::new(data::Recorder::default());
    let host=Arc::new(FakeHost::new());data::register(&host,50_000);
    let (dock,cx)=cx.add_window_view(|window,cx|{
        let registry=Registry::default().with_files(data::ROOT).with_editor(editor.clone());
        let mut d=Dock::new(host.clone(),registry,Surface::Build,cx);
        d.open(Tab::panel(Kind::Files),window,cx);d
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH,theme::WINDOW_HEIGHT));cx.run_until_parked();
    let files=cx.update(|_,cx|dock.read(cx).files().unwrap());
    assert_eq!(host.calls().iter().filter(|c| c.command=="read_directory").count(),1);
    assert!(!host.calls().iter().any(|c|c.command=="explorer_list_files"));
    assert_eq!(cx.update(|_,cx|files.read(cx).mark("README.md").map(str::to_owned)),Some("modified".into()));
    let anchor=cx.debug_bounds("file-4").unwrap().center();
    let start=Instant::now();cx.simulate_click(anchor,Modifiers::default());cx.run_until_parked();
    println!("Expand 50,000 files including fake response, sorting and layout: {:?}",start.elapsed());
    assert_eq!(cx.update(|_,cx|files.read(cx).count()),50_012);
    assert_eq!(anchor,cx.debug_bounds("file-4").unwrap().center());
    assert!(cx.debug_bounds("file-40000").is_none());
    let position=cx.debug_bounds("tree").unwrap().center();
    cx.simulate_event(ScrollEvent{position,delta:ScrollDelta::Lines(point(0.,-10.)),..Default::default()});cx.run_until_parked();
    assert!(cx.update(|_,cx|files.read(cx).top())>0);
    let search=cx.debug_bounds("files-search").unwrap().center();
    cx.simulate_click(search,Modifiers::default());cx.simulate_input("case");cx.run_until_parked();
    assert_eq!(cx.update(|_,cx|files.read(cx).count()),50);
    let start=Instant::now();cx.simulate_input("_49999.rs");cx.run_until_parked();
    println!("Cached search, nine keystrokes including GPUI: {:?}",start.elapsed());
    assert!(cx.update(|_,cx|files.read(cx).path(0).unwrap().ends_with("case_49999.rs")));
    cx.simulate_keystrokes("enter");cx.run_until_parked();
    let path=format!("{}\\tests\\case_49999.rs",data::ROOT);
    assert_eq!(editor.0.borrow()[0],(path.clone(),1,1));
    cx.update(|w,cx|dock.update(cx,|d,cx|{
        assert!(d.open_file(&path,12,3,w,cx));assert_eq!(d.tabs().count(),2);
        d.file_changed(&path,"case.rs".into(),aurora_ui::Name::FileRead,true,cx);
        assert!(d.has_unsaved_files());
        d.file_changed(&path,"case.rs".into(),aurora_ui::Name::FileRead,false,cx);
        d.close(d.active().unwrap(),w,cx);
    }));cx.run_until_parked();
    assert!(editor.0.borrow().is_empty());
}

#[gpui_kit::test]
fn watcher_and_repeated_project_release(cx:&mut TestAppContext){
    cx.update(gpui_kit::init);cx.update(|cx|theme::init(cx,theme::Appearance::Light));
    let host=Arc::new(FakeHost::new());data::register(&host,5000);
    let (dock,cx)=cx.add_window_view(|_,cx|Dock::new(host.clone(),Registry::default().with_files(data::ROOT),Surface::Build,cx));
    cx.simulate_resize(size(theme::COLUMN_WIDTH,theme::WINDOW_HEIGHT));
    for iteration in 0..32 {
        let weak=cx.update(|w,cx|dock.update(cx,|d,cx|{
            d.open(Tab::panel(Kind::Files),w,cx);d.files().unwrap().downgrade()
        }));cx.run_until_parked();
        let at=cx.debug_bounds("file-4").unwrap().center();cx.simulate_click(at,Modifiers::default());cx.run_until_parked();
        assert_eq!(cx.update(|_,cx|weak.upgrade().unwrap().read(cx).count()),5012);
        if iteration==0 {
            let reads=||host.calls().iter().filter(|c|c.command=="read_directory").count();
            let before=reads();
            host.emit("fs-changed",json!({"kind":"modify","paths":[format!("{}\\tests\\case.rs",data::ROOT)]}));
            cx.run_until_parked();cx.executor().advance_clock(theme::motion::BASE);cx.run_until_parked();
            assert_eq!(reads(),before+1);
        }
        cx.update(|w,cx|dock.update(cx,|d,cx|d.close(d.active().unwrap(),w,cx)));cx.run_until_parked();
        assert!(weak.upgrade().is_none());
    }
}

#[gpui_kit::test]
fn a_folder_opens_in_explorer_from_its_menu(cx:&mut TestAppContext){
    cx.update(gpui_kit::init);cx.update(|cx|theme::init(cx,theme::Appearance::Dark));
    let host=Arc::new(FakeHost::new());data::register(&host,10);
    host.answer("reveal_in_explorer",json!(null));
    let (_,cx)=cx.add_window_view(|window,cx|{
        let dock=cx.new(|cx|{
            let mut d=Dock::new(host.clone(),Registry::default().with_files(data::ROOT).with_terminal(Some(data::ROOT.into())),Surface::Build,cx);
            d.open(Tab::panel(Kind::Files),window,cx);d
        });
        gpui_kit::component::Root::new(dock,window,cx)
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH,theme::WINDOW_HEIGHT));cx.run_until_parked();
    let folder=cx.debug_bounds("file-0").unwrap().center();
    cx.simulate_mouse_down(folder,MouseButton::Right,Modifiers::default());
    cx.simulate_mouse_up(folder,MouseButton::Right,Modifiers::default());cx.run_until_parked();
    // Open in integrated terminal, then Open in File Explorer.
    cx.simulate_keystrokes("down down enter");cx.run_until_parked();
    let asked:Vec<_>=host.calls().into_iter().filter(|c|c.command=="reveal_in_explorer").collect();
    assert_eq!(asked.len(),1,"{:?}",host.calls().iter().map(|c|c.command.clone()).collect::<Vec<_>>());
    assert!(asked[0].args["path"].as_str().unwrap().starts_with(data::ROOT));
}

#[gpui_kit::test]
fn the_tree_is_walked_and_unfolded_with_the_keyboard(cx:&mut TestAppContext){
    cx.update(gpui_kit::init);cx.update(|cx|theme::init(cx,theme::Appearance::Dark));
    let host=Arc::new(FakeHost::new());data::register(&host,10);
    let (dock,cx)=cx.add_window_view(|window,cx|{
        let mut d=Dock::new(host.clone(),Registry::default().with_files(data::ROOT),Surface::Build,cx);
        d.open(Tab::panel(Kind::Files),window,cx);d
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH,theme::WINDOW_HEIGHT));cx.run_until_parked();
    let files=cx.update(|_,cx|dock.read(cx).files().unwrap());
    let count=|cx:&mut gpui_kit::VisualTestContext|cx.update(|_,cx|files.read(cx).count());
    let closed=count(cx);
    // A click on the first folder unfolds it; Left folds, Right unfolds again.
    let at=cx.debug_bounds("file-0").unwrap().center();
    cx.simulate_click(at,Modifiers::default());cx.run_until_parked();
    let opened=count(cx);
    assert!(opened>closed);
    cx.simulate_keystrokes("left");cx.run_until_parked();
    assert_eq!(count(cx),closed);
    cx.simulate_keystrokes("right");cx.run_until_parked();
    assert_eq!(count(cx),opened);
}
