//! The Phone tab against a made-up engine and stream: no emulator is started.
use aurora_host::FakeHost;
use aurora_panels::phone::{Hooks, Phone};
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::{
    point, px, size, AppContext as _, Entity, Modifiers, MouseButton, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext,
};
use serde_json::{json, Value};
use std::{any::Any, cell::RefCell, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

/// The made-up stream: what was asked for, where its frames go, and how many
/// streams were ended.
#[derive(Default)]
struct Stream {
    asked: Vec<(String, u32, u32)>,
    frames: Option<async_channel::Sender<Vec<u8>>>,
    ended: usize,
    refuse: bool,
}

type Shared = Rc<RefCell<Stream>>;

struct Guard(Shared);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.borrow_mut().ended += 1;
    }
}

fn hooks(stream: &Shared, skins: Option<PathBuf>) -> Hooks {
    let stream = stream.clone();
    Hooks {
        watch: Some(Box::new(move |serial, width, height, frames| {
            let mut s = stream.borrow_mut();
            if s.refuse {
                return Err("The picture could not start.".into());
            }
            s.asked.push((serial.to_string(), width, height));
            s.frames = Some(frames);
            drop(s);
            Ok(Box::new(Guard(stream.clone())) as Box<dyn Any>)
        })),
        skins,
        screenshot: Box::new(|_, _, _, _| {}),
        open_settings: Box::new(|_, _| {}),
    }
}

/// A frame as the engine packs it.
fn frame(width: u32, height: u32) -> Vec<u8> {
    let mut jpeg = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(width / 10, height / 10, image::Rgb([200, 40, 40]))
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .unwrap();
    let mut out = width.to_le_bytes().to_vec();
    out.extend_from_slice(&height.to_le_bytes());
    out.extend(jpeg.into_inner());
    out
}

/// Made-up device pictures of the skin's own shape.
fn skins() -> PathBuf {
    let folder = std::env::temp_dir().join(format!("aurora-skins-{}", std::process::id()));
    let galaxy = folder.join("galaxy-s24-ultra");
    std::fs::create_dir_all(&galaxy).unwrap();
    for (name, w, h) in [("frame-titanium-black.png", 159, 325), ("screen-mask.png", 144, 312)] {
        image::RgbaImage::new(w, h).save(galaxy.join(name)).unwrap();
    }
    folder
}

fn send(stream: &Shared, bytes: Vec<u8>, cx: &mut VisualTestContext) {
    let frames = stream.borrow().frames.clone().expect("a stream was asked for");
    frames.force_send(bytes).unwrap();
    cx.run_until_parked();
}

fn state(running: bool) -> Value {
    json!({
        "ready": true, "missing": [], "starting": [],
        "phones": [{"name": "pixel", "displayName": "Made-up Pixel", "kind": "Phone",
                    "width": 1080, "height": 2340, "target": "Android 16", "runnable": true}],
        "running": if running { json!([{"serial": "emulator-5554", "avdName": "pixel", "fast": true}]) } else { json!([]) },
        "current": if running { json!("emulator-5554") } else { Value::Null },
    })
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<FakeHost>,
    stream: &Shared,
    skins: Option<PathBuf>,
) -> (Entity<Phone>, &'a mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let made = Rc::new(RefCell::new(None));
    let (slot, source, stream) = (made.clone(), host.clone(), stream.clone());
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let hooks = Rc::new(hooks(&stream, skins));
        let phone = cx.new(|cx| Phone::new(source, hooks, window, cx));
        *slot.borrow_mut() = Some(phone.clone());
        Root::new(phone, window, cx)
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    cx.run_until_parked();
    let phone = made.borrow().clone().unwrap();
    (phone, cx)
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let at = cx.debug_bounds(name).unwrap().center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn calls(host: &FakeHost, command: &str) -> Vec<Value> {
    host.calls()
        .into_iter()
        .filter(|c| c.command == command)
        .map(|c| c.args)
        .collect()
}

#[gpui_kit::test]
fn a_start_is_asked_once_and_the_list_is_read_again(cx: &mut TestAppContext) {
    let host = Arc::new(FakeHost::new());
    host.answer("phone_panel_state", state(false))
        .answer("phone_panel_start", json!({"serial": "emulator-5554", "avdName": "pixel", "fast": true}));
    let (_phone, cx) = open(cx, &host, &Shared::default(), None);
    let reads = calls(&host, "phone_panel_state").len();
    click(cx, "phone-start");
    assert_eq!(calls(&host, "phone_panel_start"), [json!({"avd": "pixel", "boot": "quick"})]);
    assert!(calls(&host, "phone_panel_state").len() > reads);
}

#[gpui_kit::test]
fn buttons_touches_and_keys_reach_the_phone_in_order(cx: &mut TestAppContext) {
    let host = Arc::new(FakeHost::new());
    host.answer("phone_panel_state", state(true))
        .answer("phone_panel_button", Value::Null)
        .answer("phone_panel_touch", Value::Null)
        .answer("phone_panel_keyboard", Value::Null)
        .answer("phone_panel_stop", Value::Null);
    let stream = Shared::default();
    let (_phone, cx) = open(cx, &host, &stream, None);
    click(cx, "home");
    click(cx, "volume_up");
    assert_eq!(
        calls(&host, "phone_panel_button"),
        [
            json!({"serial": "emulator-5554", "name": "home"}),
            json!({"serial": "emulator-5554", "name": "volume_up"})
        ]
    );
    // Until a picture arrives there is nothing to touch.
    click(cx, "phone-screen");
    assert!(calls(&host, "phone_panel_touch").is_empty());
    send(&stream, frame(1080, 2340), cx);
    let shown = cx.debug_bounds("phone-picture").unwrap();
    let a = shown.origin + point(shown.size.width * 0.5, shown.size.height * 0.25);
    let b = shown.origin + point(shown.size.width * 0.5, shown.size.height * 0.75);
    cx.simulate_mouse_down(a, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(b, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(b, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let touches = calls(&host, "phone_panel_touch");
    let phases: Vec<_> = touches.iter().map(|t| t["phase"].as_str().unwrap()).collect();
    assert_eq!(phases, ["down", "move", "up"]);
    assert!((touches[0]["y"].as_f64().unwrap() - 0.25).abs() < 0.01, "{touches:?}");
    assert!((touches[2]["y"].as_f64().unwrap() - 0.75).abs() < 0.01, "{touches:?}");
    cx.simulate_input("hi");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let typed: Vec<_> = calls(&host, "phone_panel_keyboard")
        .iter()
        .map(|k| (k["text"].as_str().unwrap_or("").to_owned(), k["keys"].clone()))
        .collect();
    let text: String = typed.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(text, "hi");
    assert_eq!(typed.last().unwrap().1, json!(["enter"]));
    click(cx, "phone-stop");
    assert_eq!(calls(&host, "phone_panel_stop"), [json!({"serial": "emulator-5554"})]);
}

#[gpui_kit::test]
fn the_stream_is_asked_at_the_size_drawn_and_again_only_after_a_real_resize(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(FakeHost::new());
    host.answer("phone_panel_state", state(true));
    let stream = Shared::default();
    let (phone, cx) = open(cx, &host, &stream, None);
    // The window opens at the test's own size and is then made smaller.
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let first = stream.borrow().asked.clone();
    let (at, before) = (first.len(), first.last().cloned().expect("a watch"));
    assert_eq!(before.0, "emulator-5554");
    let scale = cx.update(|window, _| window.scale_factor());
    assert!(
        before.1 > 1 && (before.1 as f32) < f32::from(theme::COLUMN_WIDTH) * scale,
        "no wider than the tab: {before:?}"
    );
    assert_eq!(stream.borrow().ended, at - 1, "one stream at a time");

    send(&stream, frame(1080, 2340), cx);
    // A nudge asks for nothing new.
    cx.simulate_resize(size(theme::COLUMN_WIDTH + px(10.), theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(stream.borrow().asked.len(), at);
    // Half the height does, once, after it has settled, and ends the old one.
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT * 0.5));
    cx.run_until_parked();
    assert_eq!(stream.borrow().asked.len(), at, "not before the size settles");
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let now = stream.borrow().asked.clone();
    assert_eq!(now.len(), at + 1, "{now:?}");
    assert!(now[at].2 < before.2);
    assert_eq!(stream.borrow().ended, at);
    // The last picture stays until the new stream sends one.
    assert_eq!(cx.update(|_, cx| phone.read(cx).frame_size()), Some((1080, 2340)));
    // A broken frame is dropped, the good one before it stays.
    send(&stream, vec![1, 2, 3], cx);
    assert_eq!(cx.update(|_, cx| phone.read(cx).frame_size()), Some((1080, 2340)));
}

#[gpui_kit::test]
fn the_skin_is_worn_upright_and_turned(cx: &mut TestAppContext) {
    let host = Arc::new(FakeHost::new());
    host.answer("phone_panel_state", state(true));
    let stream = Shared::default();
    let (_phone, cx) = open(cx, &host, &stream, Some(skins()));
    send(&stream, frame(1440, 3120), cx);
    let skin = cx.debug_bounds("phone-skin").expect("the Galaxy frame");
    let screen = cx.debug_bounds("phone-picture").unwrap();
    assert!(skin.contains(&screen.origin) && skin.size.width > screen.size.width);
    let rail = cx.debug_bounds("home").expect("the rail");
    assert!(rail.left() >= skin.right(), "{rail:?} beside {skin:?}");
    // Turned on its side: the same skin, lying down.
    send(&stream, frame(3120, 1440), cx);
    let skin = cx.debug_bounds("phone-skin").unwrap();
    let screen = cx.debug_bounds("phone-picture").unwrap();
    assert!(skin.size.width > skin.size.height && screen.size.width > screen.size.height);
    assert!(cx.debug_bounds("home").unwrap().left() >= skin.right());
    // Another shape of phone gets a plain screen.
    send(&stream, frame(1000, 1600), cx);
    assert!(cx.debug_bounds("phone-skin").is_none());
}

#[gpui_kit::test]
fn the_stream_ends_when_the_panel_hides_or_another_tab_is_picked(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    host.answer("phone_panel_state", state(true));
    let stream = Shared::default();
    let made = Rc::new(RefCell::new(None));
    let (slot, source, live) = (made.clone(), host.clone(), stream.clone());
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let registry = Registry::default().with_phone(hooks(&live, None));
        let dock = cx.new(|cx| Dock::new(source, registry, Surface::Build, cx));
        dock.update(cx, |dock, cx| dock.open(Tab::panel(Kind::Phone), window, cx));
        *slot.borrow_mut() = Some(dock.clone());
        Root::new(dock, window, cx)
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    cx.run_until_parked();
    let dock = made.borrow().clone().unwrap();
    let counts = |stream: &Shared| (stream.borrow().asked.len(), stream.borrow().ended);
    assert_eq!(counts(&stream), (1, 0));
    cx.update(|window, cx| dock.update(cx, |d, cx| d.open(Tab::panel(Kind::New), window, cx)));
    cx.run_until_parked();
    assert_eq!(counts(&stream), (1, 1), "another tab");
    cx.update(|window, cx| dock.update(cx, |d, cx| d.open(Tab::panel(Kind::Phone), window, cx)));
    cx.run_until_parked();
    cx.run_until_parked();
    assert_eq!(counts(&stream), (2, 1));
    cx.update(|window, cx| dock.update(cx, |d, cx| d.toggle(window, cx)));
    cx.run_until_parked();
    assert_eq!(counts(&stream), (2, 2), "the panel hidden");
}

#[gpui_kit::test]
fn without_a_phone_the_tab_says_why_and_offers_the_way_on(cx: &mut TestAppContext) {
    let host = Arc::new(FakeHost::new());
    host.answer(
        "phone_panel_state",
        json!({"missing": [{"id": "sdk", "title": "No Android SDK", "fix": "Set its folder."}]}),
    );
    let (phone, cx) = open(cx, &host, &Shared::default(), None);
    assert!(cx.debug_bounds("phone-settings").is_some(), "setup incomplete");
    assert!(cx.debug_bounds("phone-start").is_none());
    host.fail("phone_panel_state", "adb is not answering");
    host.emit("aurora:phone-changed", json!({}));
    cx.run_until_parked();
    host.answer("phone_panel_state", state(false));
    host.emit("aurora:phone-changed", json!({}));
    cx.run_until_parked();
    assert!(cx.debug_bounds("phone-start").is_some(), "read again when told");
    cx.update(|_, cx| assert!(phone.read(cx).status().is_none()));
}

#[gpui_kit::test]
fn a_start_the_engine_has_can_be_cancelled(cx: &mut TestAppContext) {
    let host = Arc::new(FakeHost::new());
    let mut coming = state(false);
    coming["starting"] = json!([{"avd": "pixel", "stage": "booting"}]);
    host.answer("phone_panel_state", coming)
        .answer("phone_panel_cancel_start", Value::Null);
    let (_phone, cx) = open(cx, &host, &Shared::default(), None);
    assert!(cx.debug_bounds("phone-start").is_none(), "no second start");
    click(cx, "phone-cancel");
    assert_eq!(calls(&host, "phone_panel_cancel_start"), [json!({"avd": "pixel"})]);
}

#[gpui_kit::test]
fn the_header_says_who_and_how_and_an_ended_picture_can_be_tried_again(cx: &mut TestAppContext) {
    let host = Arc::new(FakeHost::new());
    host.answer("phone_panel_state", state(true))
        .answer("phone_panel_screenshot", json!("cG5n"))
        .answer("phone_panel_touch", Value::Null);
    let stream = Shared::default();
    let (phone, cx) = open(cx, &host, &stream, None);
    let status = |cx: &mut VisualTestContext| cx.update(|_, cx| phone.read(cx).status());
    send(&stream, frame(1080, 2340), cx);
    assert_eq!(status(cx), Some("Live"));
    host.emit("aurora:phone-agent-activity", json!({"active": true}));
    cx.run_until_parked();
    assert_eq!(status(cx), Some("Agent is using the phone"));
    host.emit("aurora:phone-agent-activity", json!({"active": false}));
    host.emit(
        "aurora:phone-stream-state",
        json!({"serial": "emulator-5554", "state": "reconnecting"}),
    );
    cx.run_until_parked();
    assert_eq!(status(cx), Some("Reconnecting…"));
    host.emit(
        "aurora:phone-stream-state",
        json!({"serial": "emulator-5554", "state": "ended", "message": "It went quiet."}),
    );
    cx.run_until_parked();
    assert_eq!(status(cx), Some("Not connected"));
    let asked = stream.borrow().asked.len();
    click(cx, "phone-retry");
    cx.run_until_parked();
    assert_eq!(stream.borrow().asked.len(), asked + 1, "a new watch");
    // The wheel is one finger: down where the pointer is, dragged, lifted.
    send(&stream, frame(1080, 2340), cx);
    let at = cx.debug_bounds("phone-picture").unwrap().center();
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., -2.)),
        ..Default::default()
    });
    cx.run_until_parked();
    cx.executor().advance_clock(theme::motion::REVEAL);
    cx.run_until_parked();
    let phases: Vec<_> = calls(&host, "phone_panel_touch")
        .iter()
        .map(|t| t["phase"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(phases, ["down", "move", "up"]);
    click(cx, "screenshot");
    assert_eq!(calls(&host, "phone_panel_screenshot"), [json!({"serial": "emulator-5554"})]);
}

#[gpui_kit::test]
fn a_stream_that_cannot_start_says_why(cx: &mut TestAppContext) {
    let host = Arc::new(FakeHost::new());
    host.answer("phone_panel_state", state(true));
    let stream = Shared::default();
    stream.borrow_mut().refuse = true;
    let (phone, cx) = open(cx, &host, &stream, None);
    assert_eq!(cx.update(|_, cx| phone.read(cx).status()), Some("Not connected"));
}
