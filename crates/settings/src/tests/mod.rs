//! The settings page in a windowless test window, on a made-up engine that
//! keeps what is written to it.

mod agent;
mod diagnostics;
mod file_icons;
mod frame;
mod lights;
mod models;
mod native;
mod preferences;
mod profile;
mod tool_icons;
mod tools;
mod about;
mod words;

use std::sync::{Arc, Mutex};

use aurora_host::{FakeHost, Host};
use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
// By name, not `gpui_kit::*`: the glob brings a `test` macro that recurses.
use gpui_kit::{px, size, AppContext as _, ElementId, Entity, TestAppContext, VisualTestContext};
use serde_json::{json, Map, Value};

use crate::{PageId, SettingsPage};

/// The made-up engine's saved rows.
#[derive(Default)]
pub(crate) struct Db {
    pub app: Map<String, Value>,
    pub prefs: Map<String, Value>,
    pub seeded: bool,
    pub lights: bool,
}

pub(crate) fn database() -> Db {
    Db {
        seeded: true,
        ..Db::default()
    }
}

pub(crate) fn engine(db: Db) -> (Arc<FakeHost>, Arc<Mutex<Db>>) {
    let host = Arc::new(FakeHost::new());
    let db = Arc::new(Mutex::new(db));
    let on = |name: &str, answer: fn(&mut Db, &Value) -> Value| {
        let db = db.clone();
        host.answer_with(name, move |args| Ok(answer(&mut db.lock().unwrap(), args)));
    };
    on("get_app_settings", |db, _| Value::Object(db.app.clone()));
    on("save_app_settings_entries", |db, args| {
        for entry in args["entries"].as_array().unwrap() {
            db.app
                .insert(entry[0].as_str().unwrap().to_string(), entry[1].clone());
        }
        Value::Null
    });
    on("client_prefs_get", |db, _| {
        json!({ "seeded": db.seeded, "values": db.prefs })
    });
    on("client_prefs_save", |db, args| {
        for entry in args["entries"].as_array().unwrap() {
            db.prefs
                .insert(entry[0].as_str().unwrap().to_string(), entry[1].clone());
        }
        Value::Null
    });
    on("lights_feature_get", |db, _| json!(db.lights));
    on("lights_feature_set", |db, args| {
        db.lights = args["enabled"].as_bool().unwrap();
        json!(db.lights)
    });
    on("get_all_providers", |_, _| {
        json!([{
            "id": "acme", "name": "Acme", "baseUrl": "https://api.example.test/v1",
            "apiKey": "made-up", "enabled": true, "requiresApiKey": true, "nickname": null,
        }])
    });
    on("list_provider_models", |_, _| {
        json!([{
            "id": "acme::swift-1", "providerId": "acme", "modelKey": "swift-1",
            "label": "Swift 1", "enabled": true, "contextWindow": null,
        }])
    });
    (host, db)
}

pub(crate) struct Fixture<'a> {
    pub host: Arc<FakeHost>,
    pub db: Arc<Mutex<Db>>,
    pub page: Entity<SettingsPage>,
    pub cx: &'a mut VisualTestContext,
}

pub(crate) fn open<'a>(
    db: Db,
    folder: Option<std::path::PathBuf>,
    cx: &'a mut TestAppContext,
) -> Fixture<'a> {
    let (host, db) = engine(db);
    open_on(host, db, folder, cx)
}

pub(crate) fn open_on<'a>(
    host: Arc<FakeHost>,
    db: Arc<Mutex<Db>>,
    folder: Option<std::path::PathBuf>,
    cx: &'a mut TestAppContext,
) -> Fixture<'a> {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let engine: Arc<dyn Host> = host.clone();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|cx| SettingsPage::new(engine, folder, window, cx));
        made = Some(page.clone());
        Root::new(page, window, cx)
    });
    // Tall enough that nothing has to be scrolled to be clicked.
    cx.simulate_resize(size(px(1200.0), px(6000.0))); // theme-exempt: test window
    cx.run_until_parked();
    Fixture {
        host,
        db,
        page: made.unwrap(),
        cx,
    }
}

impl Fixture<'_> {
    pub fn click(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.cx.update(|window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        });
        self.cx.run_until_parked();
    }

    /// The `at`th word of a segmented control.
    pub fn pick(&mut self, segmented: &'static str, at: usize) {
        self.click((
            ElementId::from(segmented),
            gpui_kit::SharedString::from(at.to_string()),
        ));
    }

    pub fn show(&mut self, page: PageId, tab: &'static str) {
        let view = self.page.clone();
        self.cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.open(page, window, cx);
                if !tab.is_empty() {
                    view.show_tab(tab, cx);
                }
            });
        });
        self.cx.run_until_parked();
    }

    /// `(why it failed, why it is locked)` of a row.
    pub fn row(&mut self, page: PageId, label: &str) -> Option<(Option<String>, Option<String>)> {
        let view = self.page.clone();
        self.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.page_blocks(page, cx)
                    .into_iter()
                    .flat_map(|b| b.lines)
                    .find(|l| l.label.as_ref() == label)
                    .map(|l| (l.problem, l.locked))
            })
        })
    }

    /// The arguments of every call of one command.
    pub fn calls(&self, command: &str) -> Vec<Value> {
        self.host
            .calls()
            .into_iter()
            .filter(|c| c.command == command)
            .map(|c| c.args)
            .collect()
    }

    /// Every call that changes something.
    pub fn writes(&self) -> Vec<String> {
        self.host
            .calls()
            .into_iter()
            .map(|c| c.command)
            .filter(|c| c.contains("save") || c.contains("set"))
            .filter(|c| !c.starts_with("get_"))
            .collect()
    }

    /// The `state` of a saved preference blob.
    pub fn blob(&self, key: &str) -> Value {
        let db = self.db.lock().unwrap();
        let text = db.prefs.get(key).and_then(Value::as_str).unwrap_or("null");
        serde_json::from_str(text).unwrap()
    }
}
