//! The code index in the header, from the mark to its going: what each press
//! asks the engine for, and that the second press of a double click asks for
//! nothing.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use aurora_host::FakeHost;
use aurora_panels::chips::CodeIndex;
use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{size, AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    host: Arc<FakeHost>,
    index: Entity<CodeIndex>,
    job: Arc<Mutex<Value>>,
}

fn rig(cx: &mut TestAppContext, probe: Value) -> Rig<'_> {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(cx, theme::Appearance::Dark);
    });
    let host = Arc::new(FakeHost::new());
    let job = Arc::new(Mutex::new(Value::Null));
    let said = job.clone();
    host.answer("code_index_probe", probe)
        .answer("code_index_start_build", json!({}))
        .answer("code_index_cancel_build", Value::Null)
        .answer_with("code_index_build_status", move |_| {
            let job = said.lock().expect("the job").clone();
            Ok(json!({ "index": { "built": false, "files": 0 }, "settings": { "autoBuild": true }, "job": job }))
        });
    let (source, mut made) = (host.clone(), None);
    let (_, cx) = cx.add_window_view(|window, cx| {
        let index = cx.new(|_| CodeIndex::new(source));
        made = Some(index.clone());
        Root::new(index, window, cx)
    });
    cx.simulate_resize(size(theme::WINDOW_WIDTH, theme::WINDOW_MIN_HEIGHT));
    let mut rig = Rig { cx, host, index: made.expect("the button"), job };
    let index = rig.index.clone();
    rig.cx.update(|_, cx| index.update(cx, |index, cx| index.set_project(Some("D:\\demo".into()), false, cx)));
    rig.wait(2_500);
    rig
}

impl Rig<'_> {
    fn wait(&mut self, ms: u64) {
        for _ in 0..ms / 50 {
            self.cx.executor().advance_clock(Duration::from_millis(50)); // theme-exempt: a test step
            self.cx.run_until_parked();
            self.cx.update(|window, cx| window.render_frame(cx));
        }
        self.cx.run_until_parked();
    }

    fn press(&mut self, name: &'static str) {
        let at = self.cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not drawn")).center();
        self.cx.simulate_click(at, Modifiers::default());
    }

    fn asked(&self, command: &str) -> usize {
        self.host.calls().iter().filter(|call| call.command == command).count()
    }

    fn says(&self, phase: &str, done: u64) {
        *self.job.lock().expect("the job") =
            json!({ "phase": phase, "completedFiles": done, "totalFiles": 1519, "error": null });
    }

    fn wide(&mut self) -> f32 {
        self.cx.debug_bounds("code-index").map_or(0.0, |at| f32::from(at.size.width))
    }

    fn is_shown(&mut self) -> bool {
        let index = self.index.clone();
        self.cx.update(|_, cx| index.read(cx).is_shown())
    }
}

fn open() -> Value {
    json!({ "ready": false, "indexableFiles": 1519, "overAutoCap": false, "disabled": false })
}

#[gpui_kit::test]
fn it_grows_indexes_and_goes(cx: &mut TestAppContext) {
    let mut rig = rig(cx, open());
    assert!(rig.is_shown());
    let mark = rig.wide();
    rig.press("code-index-mark");
    rig.wait(250);
    // A press on the button while the line still grows.
    rig.press("code-index-act");
    assert_eq!(rig.asked("code_index_start_build"), 0, "only opened");
    rig.wait(600);
    assert!(rig.wide() > mark * 3.0, "it did not grow: {} from {mark}", rig.wide());

    rig.says("indexing", 400);
    rig.press("code-index-act");
    rig.press("code-index-act");
    rig.wait(700);
    assert_eq!(rig.asked("code_index_start_build"), 1);
    assert_eq!(rig.asked("code_index_cancel_build"), 0, "a double click did not stop it");
    rig.says("complete", 1519);
    rig.wait(700);
    assert!(rig.is_shown(), "it says that it is done");
    rig.wait(5_000);
    assert!(!rig.is_shown(), "and goes");
}

#[gpui_kit::test]
fn stopped_it_offers_again_and_a_failure_says_why(cx: &mut TestAppContext) {
    let mut rig = rig(cx, open());
    rig.press("code-index-mark");
    rig.wait(600);
    rig.says("indexing", 400);
    rig.press("code-index-act");
    rig.wait(700);
    rig.press("code-index-act");
    rig.wait(100);
    assert_eq!(rig.asked("code_index_cancel_build"), 1);
    rig.says("cancelled", 400);
    rig.wait(1_000);
    assert!(rig.is_shown(), "still not indexed");
    rig.host.fail("code_index_start_build", "The project folder D:\\demo is not there.");
    rig.press("code-index-act");
    rig.wait(600);
    assert!(rig.is_shown() && rig.cx.debug_bounds("code-index-act").is_some(), "it can be tried again");
}

#[gpui_kit::test]
fn an_indexed_project_shows_nothing(cx: &mut TestAppContext) {
    let mut rig = rig(cx, json!({ "ready": true, "indexableFiles": 1519 }));
    assert!(!rig.is_shown());
    assert_eq!(rig.asked("code_index_probe"), 1);
    assert_eq!(rig.asked("code_index_build_status"), 0);
}
