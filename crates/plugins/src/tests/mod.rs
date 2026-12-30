//! The page in a windowless test window, on a made-up engine.

mod logic;
mod mcp;
mod skills;

use std::sync::{Arc, Mutex};

use aurora_host::{FakeHost, Host};
use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
// By name, not `gpui_kit::*`: the glob brings a `test` macro that recurses.
use gpui_kit::{px, size, AppContext as _, ElementId, Entity, TestAppContext, VisualTestContext};
use serde_json::{json, Map, Value};

use crate::PluginsPage;

pub(crate) const ROOT: &str = "C:\\work\\piano-roll";

/// Made-up servers and settings.
pub(crate) struct Db {
    pub servers: Vec<Value>,
    pub app: Map<String, Value>,
}

pub(crate) fn server(id: &str, status: &str, config: Value) -> Value {
    let mut base = json!({
        "id": id, "name": id, "transport": "stdio", "command": "npx.cmd",
        "args": ["-y", format!("@made-up/{id}")], "env": {}, "headers": {}, "url": null,
        "enabled": true, "autoStart": false, "autoApprove": true, "scope": "global",
        "source": "C:\\made-up\\.aurora\\mcp.json", "toolTimeoutSecs": null,
    });
    for (key, value) in config.as_object().unwrap() {
        base[key.as_str()] = value.clone();
    }
    let tools = if status == "connected" {
        json!([{ "name": "search_notes", "description": "Find a note." }])
    } else {
        json!([])
    };
    json!({ "config": base, "status": status, "tools": tools, "resources": [] })
}

pub(crate) fn engine(db: Db) -> (Arc<FakeHost>, Arc<Mutex<Db>>) {
    let host = Arc::new(FakeHost::new());
    let db = Arc::new(Mutex::new(db));
    let on = |name: &str, answer: fn(&mut Db, &Value) -> Value| {
        let db = db.clone();
        host.answer_with(name, move |args| Ok(answer(&mut db.lock().unwrap(), args)));
    };
    on("mcp_get_servers", |db, _| Value::Array(db.servers.clone()));
    on("mcp_load_servers", |db, _| Value::Array(db.servers.clone()));
    on("mcp_set_workspace", |db, _| Value::Array(db.servers.clone()));
    on("mcp_get_config_path", |_, _| {
        json!("C:\\made-up\\.aurora\\mcp.json")
    });
    on("mcp_check_command", |_, args| {
        json!({ "found": true, "resolved": format!("C:\\made-up\\{}", args["command"].as_str().unwrap()) })
    });
    on("mcp_add_server", |db, args| {
        let config = args["config"].clone();
        db.servers
            .push(json!({ "config": config, "status": "disconnected", "tools": [], "resources": [] }));
        Value::Null
    });
    on("mcp_update_server", |db, args| {
        let config = args["config"].clone();
        for server in &mut db.servers {
            if server["config"]["id"] == config["id"] {
                server["config"] = config.clone();
            }
        }
        Value::Null
    });
    on("mcp_toggle_server", |db, args| {
        for server in &mut db.servers {
            if server["config"]["id"] == args["id"] {
                server["config"]["enabled"] = args["enabled"].clone();
            }
        }
        Value::Null
    });
    on("mcp_remove_server", |db, args| {
        db.servers.retain(|s| s["config"]["id"] != args["id"]);
        Value::Null
    });
    on("get_app_settings", |db, _| Value::Object(db.app.clone()));
    on("save_app_settings_entries", |db, args| {
        for entry in args["entries"].as_array().unwrap() {
            db.app
                .insert(entry[0].as_str().unwrap().to_string(), entry[1].clone());
        }
        Value::Null
    });
    on("get_global_skills_path", |_, _| json!("C:\\made-up\\skills"));
    on("native_prompt_catalog", |_, _| {
        json!({ "rules": [], "skills": [
            { "storageKey": "workspace:c:/work/piano-roll/.aurora/skills/tidy/skill.md", "id": "tidy",
              "name": "Tidy", "description": "Keep files small.", "triggers": ["tidy up"], "source": "workspace" },
            { "storageKey": "global:c:/made-up/skills/write/skill.md", "id": "write",
              "name": "Write plainly", "description": "Plain words.", "triggers": [], "source": "global" },
        ]})
    });
    on("read_file_content", |_, _| {
        json!("---\nname: Tidy\n---\nSplit a file that does two things.\n")
    });
    (host, db)
}

pub(crate) struct Fixture<'a> {
    pub host: Arc<FakeHost>,
    pub db: Arc<Mutex<Db>>,
    pub page: Entity<PluginsPage>,
    pub cx: &'a mut VisualTestContext,
}

pub(crate) fn open<'a>(servers: Vec<Value>, cx: &'a mut TestAppContext) -> Fixture<'a> {
    let (host, db) = engine(Db {
        servers,
        app: Map::new(),
    });
    open_on(host, db, cx)
}

pub(crate) fn open_on<'a>(
    host: Arc<FakeHost>,
    db: Arc<Mutex<Db>>,
    cx: &'a mut TestAppContext,
) -> Fixture<'a> {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let engine: Arc<dyn Host> = host.clone();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|cx| PluginsPage::new(engine, window, cx));
        made = Some(page.clone());
        Root::new(page, window, cx)
    });
    // Tall enough that nothing has to be scrolled to be clicked.
    cx.simulate_resize(size(px(1200.0), px(6000.0))); // theme-exempt: test window
    cx.run_until_parked();
    let page = made.unwrap();
    cx.update(|_, cx| page.update(cx, |page, cx| page.set_workspace(Some(ROOT.into()), cx)));
    cx.run_until_parked();
    Fixture {
        host,
        db,
        page,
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

    pub fn shown(&mut self, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        self.cx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
    }

    /// The arguments of every call to `command`, oldest first.
    pub fn calls(&self, command: &str) -> Vec<Value> {
        self.host
            .calls()
            .into_iter()
            .filter(|c| c.command == command)
            .map(|c| c.args)
            .collect()
    }
}
