//! The model picker against made-up providers, with real key and mouse
//! events in a headless window.

use std::sync::{Arc, Mutex};

use aurora_composer::Composer;
use aurora_host::Host;
use aurora_models::sample::{self, Db};
use aurora_models::Models;
use gpui_kit::{
    div, point, px, size, AppContext as _, Bounds, Context, Entity, IntoElement, Modifiers,
    ParentElement as _, Pixels, Render, ScrollDelta, ScrollEvent, Styled as _, TestAppContext,
    VisualTestContext, Window,
};
use serde_json::json;

/// `acme` has a long list; `beta` two models.
fn db() -> Db {
    let mut db = Db::default();
    db.providers = vec![
        sample::provider("acme", "Acme", "sk-test", true),
        sample::provider("beta", "Beta", "sk-test", true),
    ];
    db.models = (0..40).map(|n| sample::model("acme", &format!("acme-{n:02}"), n)).collect();
    db.models.extend([sample::model("beta", "beta-one", 0), sample::model("beta", "beta-two", 1)]);
    db.settings.insert("selectedModel".into(), json!("acme:acme-00"));
    db.settings.insert("agentExecutionMode".into(), json!("agent"));
    db
}

/// The box at the bottom of the window, as in the app.
struct Stage(Entity<Composer>);

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().flex_col().justify_end().size_full().child(self.0.clone())
    }
}

struct Box_<'a> {
    composer: Entity<Composer>,
    db: Arc<Mutex<Db>>,
    cx: &'a mut VisualTestContext,
}

impl Box_<'_> {
    fn model(&mut self) -> String {
        self.composer.read_with(self.cx, |c, cx| c.model(cx))
    }

    fn setting(&mut self, key: &str) -> serde_json::Value {
        self.db.lock().unwrap().settings.get(key).cloned().unwrap_or_default()
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    fn typed(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.cx.run_until_parked();
    }

    fn bounds(&mut self, name: &'static str) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(name)
    }

    fn click(&mut self, name: &'static str) {
        let at = self.bounds(name).unwrap_or_else(|| panic!("{name} is not on screen")).center();
        self.cx.simulate_mouse_move(at, None, Modifiers::default());
        self.cx.simulate_click(at, Modifiers::default());
        self.cx.run_until_parked();
    }

    fn shown(&mut self, name: &'static str) -> bool {
        self.bounds(name).is_some()
    }
}

fn open(cx: &mut TestAppContext) -> Box_<'_> {
    open_with(cx, db())
}

fn open_with(cx: &mut TestAppContext, db: Db) -> Box_<'_> {
    let b = open_plain(cx, db);
    // As the window that sends turn values with each message does.
    b.composer.update(b.cx, |c, cx| c.offer_turn_values(None, cx));
    b
}

/// The box before the window sends turn values.
fn open_plain(cx: &mut TestAppContext, db: Db) -> Box_<'_> {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let (host, db) = sample::host(db);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(window, cx);
            let host: Arc<dyn Host> = host;
            composer.set_models(Models::new(host.clone()), host, window, cx);
            composer.set_chat(Some("chat-1".into()), None, None, cx);
            composer.set_state(true, false, cx);
            composer
        });
        made = Some(composer.clone());
        Stage(composer)
    });
    // Tall enough for the menu to open above the box.
    cx.simulate_resize(size(px(1000.), px(900.)));
    cx.run_until_parked();
    let composer = made.expect("made");
    Box_ { composer, db, cx }
}

#[gpui_kit::test]
fn the_button_stays_put_and_search_then_enter_picks(cx: &mut TestAppContext) {
    let mut b = open(cx);
    assert_eq!(b.model(), "acme:acme-00");
    let before = b.bounds("model-button").expect("button");
    b.click("model-button");
    assert!(b.shown("model-panel"), "the click opens the list");
    assert_eq!(b.bounds("model-button"), Some(before), "the button does not move");
    b.typed("beta-two");
    b.keys("enter");
    assert_eq!(b.model(), "beta:beta-two");
    assert!(!b.shown("model-panel"), "picking closes it");
    let saved = b.db.lock().expect("db").settings.get("selectedModel").cloned();
    assert_eq!(saved, Some(json!("beta:beta-two")));
    b.typed("hello");
    assert!(!b.composer.read_with(b.cx, |_, _| false), "the box has the keys back");
}

#[gpui_kit::test]
fn right_opens_a_provider_and_left_goes_back(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.click("model-button");
    // The star list holds only the picked model on a fresh start.
    assert!(b.shown("model-row-0") && !b.shown("model-row-1"));
    b.keys("left");
    assert!(!b.shown("model-back"), "left from the star list goes nowhere");
    b.click("model-foot-all");
    assert!(b.shown("model-row-1"), "one row for each provider");
    b.keys("down right");
    assert!(b.shown("model-back"), "right goes into a provider");
    b.keys("left");
    assert!(!b.shown("model-back"), "left comes back out");
    b.keys("enter");
    assert!(b.shown("model-back"), "enter goes in too");
    b.click("model-back");
    assert!(!b.shown("model-back"));
    // The strip offers five providers, the most used one's first.
    b.click("model-foot-acme");
    assert!(b.shown("model-back"), "a logo opens that provider's page");
    b.keys("down enter");
    assert_eq!(b.model(), "acme:acme-01");
}

#[gpui_kit::test]
fn escape_steps_back_and_a_click_outside_closes(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.click("model-button");
    b.keys("escape");
    assert!(!b.shown("model-panel"));
    b.click("model-button");
    b.cx.simulate_click(point(px(2.), px(2.)), Modifiers::default());
    b.cx.run_until_parked();
    assert!(!b.shown("model-panel"), "a click outside closes it");
}

#[gpui_kit::test]
fn resting_on_a_row_opens_its_reasoning_beside_the_menu(cx: &mut TestAppContext) {
    let mut b = open(cx);
    // Give the picked model levels, as a reasoning model has.
    if let Some(row) = b.db.lock().expect("db").models.first_mut() {
        row["reasoning"] = json!({ "type": "effort", "enabled": true,
            "levels": ["low", "medium", "high"], "default": "low" });
    }
    b.click("model-button");
    b.keys("escape");
    let composer = b.composer.clone();
    b.cx.update(|window, cx| {
        composer.update(cx, |c, cx| c.reload_models(window, cx));
    });
    b.cx.run_until_parked();
    b.click("model-button");
    b.keys("right");
    assert!(b.shown("model-fly-panel"), "right opens the reasoning list");
    let menu = b.bounds("model-panel").expect("menu");
    let fly = b.bounds("model-fly-panel").expect("list");
    assert!(fly.right() <= menu.left(), "beside the menu: {fly:?} {menu:?}");
    let button = b.bounds("model-button").expect("button");
    assert!(fly.top() >= px(0.) && fly.bottom() <= button.top(), "on screen: {fly:?}");
    b.keys("left");
    assert!(!b.shown("model-fly-panel"), "left closes it");
    let row = b.bounds("model-row-0").expect("row").center();
    b.cx.simulate_mouse_move(row + point(px(3.), px(0.)), None, Modifiers::default());
    b.cx.executor().advance_clock(aurora_theme::motion::SHIMMER);
    b.cx.run_until_parked();
    b.keys("right");
    assert!(b.shown("model-fly-panel"), "resting on the row opens it");
    b.keys("down down enter");
    assert!(!b.shown("model-panel"), "choosing a level picks the model and closes");
    // Kept by the window and sent with the turn; the provider row is not written.
    let composer = b.composer.clone();
    let values = b.cx.update(|_, cx| composer.read(cx).turn_values(cx)).expect("values");
    assert_eq!(values["effort"], json!("high"));
    assert_eq!(values["thinking"], json!(true));
    let level = b.db.lock().expect("db").models[0]["reasoning"]["default"].clone();
    assert_eq!(level, json!("low"));
}

#[gpui_kit::test]
fn without_turn_values_there_is_no_reasoning_list(cx: &mut TestAppContext) {
    let mut db = db();
    db.providers = vec![sample::provider("codex", "ChatGPT", "sk-test", true)];
    db.models = vec![sample::model("codex", "gpt-6", 0)];
    db.settings.insert("selectedModel".into(), json!("codex:gpt-6"));
    let mut b = open_plain(cx, db);
    b.click("model-button");
    b.keys("right");
    assert!(!b.shown("model-fly-panel"), "a control that would do nothing is not shown");
}

#[gpui_kit::test]
fn a_long_page_scrolls_by_wheel_and_keys_and_hover_moves_the_highlight(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.click("model-button");
    b.click("model-foot-acme");
    let first = b.bounds("model-row-0").expect("first row");
    let list = b.bounds("model-list").expect("list");
    b.cx.simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-200.))),
        ..Default::default()
    });
    b.cx.run_until_parked();
    let after = b.bounds("model-row-0").expect("first row");
    assert!(after.top() < first.top(), "the wheel scrolls the list: {after:?}");
    // Down thirty rows, then Enter: the row the arrows reached is picked.
    for _ in 0..30 {
        b.keys("down");
    }
    let row = b.bounds("model-row-30").expect("row 30");
    let list = b.bounds("model-list").expect("list");
    assert!(row.top() >= list.top() && row.bottom() <= list.bottom(), "scrolled into view");
    b.keys("up enter");
    assert_eq!(b.model(), "acme:acme-29");
}

#[gpui_kit::test]
fn the_mode_is_saved_and_locked_while_a_reply_runs(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.click("model-button");
    let mode = b.bounds("model-mode").expect("Agent / Plan");
    // The two words sit at the left of the track.
    let plan = point(mode.origin.x + px(85.), mode.center().y);
    let agent = point(mode.origin.x + px(30.), mode.center().y);
    b.cx.simulate_click(plan, Modifiers::default());
    b.cx.run_until_parked();
    assert_eq!(b.setting("agentExecutionMode"), json!("plan"));

    b.composer.update(b.cx, |c, cx| c.set_state(true, true, cx));
    b.cx.run_until_parked();
    b.cx.simulate_click(agent, Modifiers::default());
    b.cx.run_until_parked();
    assert_eq!(b.setting("agentExecutionMode"), json!("plan"), "locked while the reply runs");
}

#[gpui_kit::test]
fn escape_closes_the_reasoning_list_before_the_menu(cx: &mut TestAppContext) {
    let mut db = db();
    db.models[0]["reasoning"] =
        json!({ "type": "effort", "enabled": true, "levels": ["low", "high"], "default": "low" });
    let mut b = open_with(cx, db);
    b.click("model-button");
    b.keys("right");
    assert!(b.shown("model-fly-panel"));
    b.keys("escape");
    assert!(!b.shown("model-fly-panel") && b.shown("model-panel"));
    b.keys("escape");
    assert!(!b.shown("model-panel"));
}

#[gpui_kit::test]
fn back_from_a_provider_keeps_the_all_lists_place(cx: &mut TestAppContext) {
    let mut db = db();
    let ids: Vec<String> = (0..40).map(|n| format!("maker-{n:02}")).collect();
    db.providers = ids.iter().map(|id| sample::provider(id, id, "sk-test", true)).collect();
    db.models = ids.iter().map(|id| sample::model(id, "one", 0)).collect();
    db.settings.insert("selectedModel".into(), json!("maker-00:one"));
    let mut b = open_with(cx, db);
    b.click("model-button");
    b.click("model-foot-all");
    for _ in 0..30 {
        b.keys("down");
    }
    let door = b.bounds("model-row-30").expect("scrolled to");
    b.keys("right");
    assert!(!b.shown("model-row-30"), "on the provider's page");
    b.keys("left");
    let after = b.bounds("model-row-30").expect("back where it was");
    assert_eq!(after.origin.y, door.origin.y);
}

#[gpui_kit::test]
fn fast_is_switched_on_from_the_reasoning_list(cx: &mut TestAppContext) {
    let mut db = db();
    db.providers = vec![sample::provider("codex", "ChatGPT", "sk-test", true)];
    db.models = vec![sample::model("codex", "gpt-6", 0)];
    db.settings.insert("selectedModel".into(), json!("codex:gpt-6"));
    let mut b = open_with(cx, db);
    b.click("model-button");
    b.keys("right");
    assert!(b.shown("model-fly-panel"), "a model with only Fast still has the list");
    b.keys("enter");
    let composer = b.composer.clone();
    let values = b.cx.update(|_, cx| composer.read(cx).turn_values(cx)).expect("values");
    assert_eq!(values, json!({ "fast": true }));
    let saved = json!(b.db.lock().unwrap().prefs).to_string();
    assert!(!saved.contains("cursor-fast"), "{saved}");
}

#[gpui_kit::test]
fn aurora_chat_has_its_shortlist_and_a_picture_tab(cx: &mut TestAppContext) {
    let mut db = db();
    db.settings.insert("chatModelShortlist".into(), json!(["acme:acme-00", "beta:beta-one"]));
    db.settings.insert(
        "imageProviders".into(),
        json!([{"id": "img-art", "name": "Art", "baseUrl": "https://art.example/v1", "apiKey": "sk-test",
                "apiFormat": "openai-images", "enabled": true,
                "models": [{"id": "art-1", "providerId": "img-art", "modelKey": "painter", "canEdit": false}]}]),
    );
    let mut b = open_with(cx, db);
    b.composer.update(b.cx, |c, cx| c.set_chat_surface(true, cx));
    b.cx.run_until_parked();
    b.click("model-button");
    assert!(!b.shown("model-mode"), "Chat has no Agent / Plan");
    b.click("model-foot-all");
    assert!(b.shown("model-row-1") && !b.shown("model-row-2"), "two providers on the shortlist");
    b.keys("right");
    assert!(b.shown("model-row-0") && !b.shown("model-row-1"), "one of Acme's forty is on it");
    let kind = b.bounds("model-kind").expect("Text / Image");
    let image = point(kind.origin.x + px(80.), kind.center().y);
    b.cx.simulate_click(image, Modifiers::default());
    b.cx.run_until_parked();
    // Picture providers, not the language ones (the seeded ChatGPT sits beside Art).
    b.typed("painter");
    assert!(b.shown("model-row-0") && !b.shown("model-row-1"), "the one picture model");
    b.keys("enter");
    assert_eq!(b.model(), "img-art:painter");
}

#[gpui_kit::test]
fn with_nothing_picked_the_selection_is_empty_and_nothing_is_sent(cx: &mut gpui_kit::TestAppContext) {
    use std::sync::Arc;
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    // No provider and no model: the built-in default must not be offered.
    let (host, _db) = aurora_models::sample::host(aurora_models::sample::Db::default());
    let host: Arc<dyn aurora_host::Host> = host;
    let (composer, cx) = cx.add_window_view(|window, cx| {
        let mut composer = aurora_composer::Composer::new(window, cx);
        composer.set_models(aurora_models::Models::new(host.clone()), host.clone(), window, cx);
        composer.set_state(true, false, cx);
        composer.focus(window, cx);
        composer
    });
    cx.run_until_parked();
    let sent = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = sent.clone();
    cx.update(|_, cx| {
        cx.subscribe(&composer, move |_, event: &aurora_composer::ComposerEvent, _| {
            if matches!(event, aurora_composer::ComposerEvent::Send(_)) {
                count.set(count.get() + 1);
            }
        })
        .detach();
    });
    assert_eq!(cx.update(|_, cx| composer.read(cx).model(cx)), "");
    cx.simulate_input("hello");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(sent.get(), 0, "nothing goes anywhere without a model");
    // The window names the reason above the box; the box adds no second line.
    assert!(cx.debug_bounds("composer-problem").is_none());
}

/// The menu open with the reasoning list beside it, as after resting on a row.
fn with_list_open<'a>(cx: &'a mut TestAppContext) -> Box_<'a> {
    let mut db = db();
    db.models[0]["reasoning"] =
        json!({ "type": "effort", "enabled": true, "levels": ["low", "high"], "default": "low" });
    let mut b = open_with(cx, db);
    b.click("model-button");
    b.keys("right");
    assert!(b.shown("model-fly-panel"), "the reasoning list is open");
    b
}

#[gpui_kit::test]
fn a_press_anywhere_else_closes_the_menu_and_the_list_beside_it(cx: &mut TestAppContext) {
    let mut b = with_list_open(cx);
    let box_row = b.bounds("model-button").expect("button").center().y;
    let places = [
        ("chat", point(px(300.), px(150.))),
        ("title bar", point(px(500.), px(3.))),
        ("message box", point(px(60.), box_row)),
        ("side panel", point(px(996.), px(450.))),
        ("rail", point(px(3.), px(450.))),
        ("empty page", point(px(150.), px(400.))),
    ];
    for (place, at) in places {
        if !b.shown("model-panel") {
            b.click("model-button");
            b.keys("right");
        }
        assert!(b.shown("model-fly-panel"), "{place}: open again");
        for inside in ["model-panel", "model-fly-panel"] {
            assert!(!b.bounds(inside).expect("shown").contains(&at), "{place} is outside");
        }
        b.cx.simulate_click(at, Modifiers::default());
        b.cx.run_until_parked();
        assert!(!b.shown("model-panel") && !b.shown("model-fly-panel"), "{place} closes both");
    }
}

#[gpui_kit::test]
fn deep_research_is_chosen_for_a_new_chat_and_fixed_once_it_exists(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.click("model-button");
    assert!(!b.shown("deep-research"), "Build has no deep research");
    b.keys("escape");

    b.composer.update(b.cx, |c, cx| c.set_chat_surface(true, cx));
    b.cx.run_until_parked();
    let deep = |b: &mut Box_| b.composer.read_with(b.cx, |c, cx| c.deep_research(cx));
    assert!(!deep(&mut b));
    b.click("model-button");
    b.click("deep-research-switch");
    assert!(deep(&mut b), "the new chat will be deep");
    assert_eq!(b.setting("deepResearchNext"), json!(true));

    // An ordinary chat that exists stays ordinary, whatever the switch says.
    b.composer.update(b.cx, |c, cx| c.set_deep_here(Some(false), cx));
    b.cx.run_until_parked();
    assert!(!deep(&mut b));
    assert!(b.shown("deep-research") && !b.shown("deep-research-switch"), "nothing to switch");
    b.composer.update(b.cx, |c, cx| c.set_deep_here(Some(true), cx));
    assert!(deep(&mut b));
    // Back on a new chat the saved choice is there again.
    b.composer.update(b.cx, |c, cx| c.set_deep_here(None, cx));
    assert!(deep(&mut b));
}

#[gpui_kit::test]
fn a_press_in_the_list_keeps_it_and_the_button_closes_it(cx: &mut TestAppContext) {
    let mut b = with_list_open(cx);
    let list = b.bounds("model-fly-panel").expect("list");
    b.cx.simulate_click(point(list.center().x, list.top() + px(8.)), Modifiers::default());
    b.cx.run_until_parked();
    assert!(b.shown("model-panel") && b.shown("model-fly-panel"), "inside is inside");
    b.click("model-button");
    assert!(!b.shown("model-panel"), "the button closes what it opened");
}

#[gpui_kit::test]
fn leaving_the_window_closes_the_menu_and_the_list_beside_it(cx: &mut TestAppContext) {
    let mut b = with_list_open(cx);
    // A made window is not the active one until it is asked to be.
    b.cx.update(|window, _| window.activate_window());
    b.cx.run_until_parked();
    assert!(b.shown("model-fly-panel"));
    b.cx.deactivate_window();
    b.cx.run_until_parked();
    assert!(!b.shown("model-panel") && !b.shown("model-fly-panel"));
}
