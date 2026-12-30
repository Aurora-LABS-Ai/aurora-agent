//! The tab's own behaviour, headless, with a made-up browser behind it.
use super::{BrowserTab, TabEvent};
use crate::surface::hand::Shape;
use crate::tab::devices::Device;
use crate::tab::driving::Driving;
use crate::tab::web::{HandAct, Web, WebEvent};
use crate::tab::window;
use gpui_kit::test::TestWindowExt as _;
// Named one by one: a glob would bring the kit's `test` macro over `#[test]`,
// which its own `gpui_kit::test` expands to.
use gpui_kit::{
    div, AnyView, App, AppContext as _, Context, Entity, Hsla, IntoElement, Pixels, Render, Subscription, Task,
    TestAppContext, VisualTestContext, Window,
};
use serde_json::json;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

type Listener = Rc<dyn Fn(&WebEvent, &mut App)>;

#[derive(Default)]
struct Fake {
    listener: RefCell<Option<Listener>>,
    /// Each time picking was turned on or off.
    inspects: RefCell<Vec<bool>>,
    /// What the agent's pointer was told, in order.
    hands: RefCell<Vec<HandAct>>,
}

struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

struct Handle(Rc<Fake>, AnyView);

impl Web for Handle {
    fn view(&self) -> AnyView {
        self.1.clone()
    }
    fn navigate(&self, _: &str) {}
    fn focus(&self, _: &mut Window, _: &mut App) {}
    fn back(&self) {}
    fn forward(&self) {}
    fn reload(&self) {}
    fn stop(&self) {}
    fn show_as(&self, _: Option<&Device>, _: Pixels, _: &mut App) {}
    fn inspect(&self, on: bool, _: Hsla, _: Hsla, _: &mut App) {
        self.0.inspects.borrow_mut().push(on);
    }
    fn hand(&self, act: HandAct, _: &mut App) {
        self.0.hands.borrow_mut().push(act);
    }
    fn zoom(&self, _: f64) {}
    fn find(&self, _: &str, _: bool, _: bool) {}
    fn stop_find(&self) {}
    fn screenshot(&self, _: &mut App) -> Task<Result<Vec<u8>, String>> {
        Task::ready(Ok(Vec::new()))
    }
    fn watch(&self, on: Box<dyn Fn(&WebEvent, &mut App)>, _: &mut App) -> Subscription {
        *self.0.listener.borrow_mut() = Some(Rc::from(on));
        Subscription::new(|| {})
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<BrowserTab>, Rc<Fake>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let fake = Rc::new(Fake::default());
    let web = fake.clone();
    let mut made = None;
    // Under the kit's root, as in the window: a refused link says so in a toast.
    let (_, cx) = cx.add_window_view(|window, cx| {
        let blank = cx.new(|_| Blank);
        let tab = cx.new(|cx| BrowserTab::new(Rc::new(Handle(web, blank.into())), PathBuf::new(), window, cx));
        made = Some(tab.clone());
        gpui_kit::component::Root::new(tab, window, cx)
    });
    cx.run_until_parked();
    (made.expect("made"), fake, cx)
}

fn hear(fake: &Fake, cx: &mut VisualTestContext, event: WebEvent) {
    let listener = fake.listener.borrow().clone().expect("watched");
    cx.update(|_, cx| listener(&event, cx));
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

fn shown(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.update(|window, cx| window.render_frame(cx));
    cx.debug_bounds(selector).is_some()
}

fn loaded(fake: &Fake, cx: &mut VisualTestContext) {
    hear(fake, cx, WebEvent::Address("http://localhost:1/".into()));
    hear(fake, cx, WebEvent::Loading { loading: false, back: false, forward: false });
}

/// The pointer is on the page from the agent's first tool to the end of its
/// turn, says what it does in between, and can be stopped there.
#[gpui_kit::test]
fn the_agents_pointer_stays_for_the_whole_turn(cx: &mut TestAppContext) {
    let (tab, fake, cx) = open(cx);
    loaded(&fake, cx);
    let stops = Rc::new(RefCell::new(0));
    let into = stops.clone();
    cx.update(|_, cx| {
        cx.subscribe(&tab, move |_, event: &TabEvent, _| {
            if matches!(event, TabEvent::Stop) {
                *into.borrow_mut() += 1;
            }
        })
        .detach();
    });
    let last = |fake: &Fake| fake.hands.borrow().last().cloned();
    let say = |words: &str, shape| Some(HandAct::Say { words: words.into(), shape });

    // Another chat's turn, or one that never browses, puts nothing there.
    tab.update(cx, |tab, cx| tab.agent_does("Reading a.rs", cx));
    assert!(last(&fake).is_none() && !shown(cx, "agent-stop"));

    tab.update(cx, |tab, cx| tab.agent("browser_click", true, cx));
    assert_eq!(last(&fake), say("Clicking", Shape::Arrow));
    let takes = Duration::from_millis(300); // theme-exempt: a test's time
    tab.update(cx, |tab, cx| tab.agent_goes((10., 20.), true, Some("Save"), takes, cx));
    assert_eq!(last(&fake), Some(HandAct::Go { to: (10., 20.), press: true, takes, words: "Clicking Save".into() }));
    // What it does meanwhile elsewhere waits until the tool is done.
    tab.update(cx, |tab, cx| tab.agent_does("Reading a.rs", cx));
    assert!(matches!(last(&fake), Some(HandAct::Go { .. })));
    assert!(shown(cx, "agent-stop"));
    let stop = cx.debug_bounds("agent-stop").expect("Stop on the page").center();
    cx.simulate_click(stop, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    assert_eq!(*stops.borrow(), 1);

    tab.update(cx, |tab, cx| {
        tab.agent("browser_click", false, cx);
        tab.driving = Driving::default();
        tab.cue(cx);
    });
    assert_eq!(last(&fake), say("Reading a.rs", Shape::Dots));
    tab.update(cx, |tab, cx| tab.agent_does("Thinking", cx));
    assert_eq!(last(&fake), say("Thinking", Shape::Dots));
    tab.update(cx, |tab, cx| tab.agent_left(cx));
    assert_eq!(last(&fake), Some(HandAct::Leave));
    assert!(!shown(cx, "agent-stop"));

    // A page handed to the person has no pointer of the agent's on it.
    tab.update(cx, |tab, cx| tab.agent("browser_view", true, cx));
    tab.update(cx, |tab, cx| tab.agent("browser_handoff", true, cx));
    assert_eq!(last(&fake), Some(HandAct::Leave));
}

#[gpui_kit::test]
fn inspect_stays_on_for_several_picks_and_a_load_or_escape_ends_it(cx: &mut TestAppContext) {
    let (tab, fake, cx) = open(cx);
    loaded(&fake, cx);
    let picked = Rc::new(RefCell::new(Vec::new()));
    let into = picked.clone();
    cx.update(|_, cx| {
        cx.subscribe(&tab, move |_, event: &TabEvent, _| {
            if let TabEvent::Picked(element) = event {
                into.borrow_mut().push(element.clone());
            }
        })
        .detach();
    });
    click(cx, "inspect");
    hear(&fake, cx, WebEvent::Picked(json!({ "selector": "#a" })));
    hear(&fake, cx, WebEvent::Picked(json!({ "selector": "#b" })));
    assert_eq!(picked.borrow().len(), 2);
    assert!(cx.update(|_, cx| tab.read(cx).inspecting()), "still on");

    hear(&fake, cx, WebEvent::Loading { loading: true, back: false, forward: false });
    assert!(!cx.update(|_, cx| tab.read(cx).inspecting()), "a new page has none");
    loaded(&fake, cx);
    click(cx, "inspect");
    hear(&fake, cx, WebEvent::InspectEnded);
    click(cx, "inspect");
    cx.update(|_, cx| tab.update(cx, |tab, cx| tab.stop_inspecting(cx)));
    assert_eq!(*fake.inspects.borrow(), [true, false, true, false, true, false]);
}

#[gpui_kit::test]
fn a_handed_over_page_says_what_is_asked_until_dismissed_or_driven(cx: &mut TestAppContext) {
    let (tab, _fake, cx) = open(cx);
    cx.update(|_, cx| tab.update(cx, |tab, cx| tab.hand_over("Sign in (made up)".into(), cx)));
    assert!(shown(cx, "handoff"));
    cx.update(|_, cx| tab.update(cx, |tab, cx| tab.agent("browser_handoff", true, cx)));
    assert!(shown(cx, "handoff"), "the call that asked does not take it away");
    click(cx, "handoff-dismiss");
    assert!(!shown(cx, "handoff"));
    cx.update(|_, cx| tab.update(cx, |tab, cx| tab.hand_over("A code".into(), cx)));
    cx.update(|_, cx| tab.update(cx, |tab, cx| tab.agent("browser_click", true, cx)));
    assert!(!shown(cx, "handoff"));
}

#[gpui_kit::test]
fn a_size_the_agent_gave_is_named_in_the_toolbar(cx: &mut TestAppContext) {
    let (tab, _fake, cx) = open(cx);
    assert!(!shown(cx, "frame-size"));
    cx.update(|_, cx| tab.update(cx, |tab, cx| tab.set_sized(Some((1440, 900)), cx)));
    assert!(shown(cx, "frame-size"));
    cx.update(|_, cx| tab.update(cx, |tab, cx| tab.set_sized(None, cx)));
    assert!(!shown(cx, "frame-size"));
}

/// A second tab of the same window, drawn or not.
fn another(cx: &mut VisualTestContext) -> (Entity<BrowserTab>, Rc<Fake>) {
    let fake = Rc::new(Fake::default());
    let web = fake.clone();
    let tab = cx.update(|window, cx| {
        let blank: AnyView = cx.new(|_| Blank).into();
        cx.new(|cx| BrowserTab::new(Rc::new(Handle(web, blank)), PathBuf::new(), window, cx))
    });
    cx.run_until_parked();
    (tab, fake)
}

#[gpui_kit::test]
fn every_tab_holds_one_list_of_recent_addresses(cx: &mut TestAppContext) {
    let (first, _, cx) = open(cx);
    let (second, _) = another(cx);
    let (third, _) = another(cx);
    cx.update(|_, cx| {
        second.update(cx, |tab, _| tab.history.push("http://localhost:2/"));
        first.update(cx, |tab, _| tab.history.push("http://localhost:1/"));
        let addresses = first.read(cx).history.0.clone();
        window::share_history(&addresses, &first, [&first, &second, &third], cx);
        assert_eq!(second.read(cx).history.0, ["http://localhost:1/"]);
        assert_eq!(third.read(cx).history, first.read(cx).history);
    });
}

#[gpui_kit::test]
fn open_in_your_browser_takes_web_and_mail_addresses_only(cx: &mut TestAppContext) {
    let (_tab, fake, cx) = open(cx);
    loaded(&fake, cx);
    click(cx, "tools");
    let outside = |cx: &mut VisualTestContext, url: &str| {
        hear(&fake, cx, WebEvent::Address(url.into()));
        click(cx, "outside");
        cx.opened_url()
    };
    for refused in ["file:///C:/Windows/System32/calc.exe", "javascript:alert(1)", "ms-settings:privacy", "C:/made-up/run.exe"] {
        assert_eq!(outside(cx, refused), None, "{refused} left the window");
    }
    for taken in ["http://localhost:1/a", "https://example.invalid/", "mailto:made@up.invalid"] {
        assert_eq!(outside(cx, taken).as_deref(), Some(taken));
    }
}

#[gpui_kit::test]
fn a_tab_that_leaves_the_screen_stops_inspecting(cx: &mut TestAppContext) {
    let (chat, fake, cx) = open(cx);
    let (own, own_fake) = another(cx);
    loaded(&fake, cx);
    hear(&own_fake, cx, WebEvent::Address("http://localhost:2/".into()));
    let (chat_page, own_page) = ("chat-a".to_owned(), "user-1".to_owned());
    let pages = [(&chat_page, &chat), (&own_page, &own)];
    click(cx, "inspect");
    cx.update(|_, cx| own.update(cx, |tab, cx| tab.set_inspecting(true, cx)));
    // The person's second tab comes to the front.
    cx.update(|_, cx| window::stop_unseen(Some("user-1"), pages, cx));
    assert_eq!(*fake.inspects.borrow(), [true, false]);
    assert_eq!(*own_fake.inspects.borrow(), [true], "the one on screen goes on");
    // The panel is closed.
    cx.update(|_, cx| window::stop_unseen(None, pages, cx));
    assert_eq!(*own_fake.inspects.borrow(), [true, false]);
}

#[gpui_kit::test]
fn a_handoff_for_a_page_not_on_screen_waits_for_its_tab(cx: &mut TestAppContext) {
    let (_shown, _, cx) = open(cx);
    let mut waiting = window::Handoffs::default();
    cx.update(|_, cx| waiting.hand("chat-b", "Sign in (made up)".into(), None, cx));
    let (other, _) = another(cx);
    cx.update(|_, cx| {
        waiting.deliver("chat-c", &other, cx);
        assert_eq!(other.read(cx).handed_over(), None, "another chat's");
        waiting.deliver("chat-b", &other, cx);
        assert_eq!(other.read(cx).handed_over(), Some("Sign in (made up)"));
    });
    // A page already drawn, on screen or not, is banded at once.
    cx.update(|_, cx| waiting.hand("chat-b", "A code".into(), Some(&other), cx));
    cx.update(|_, cx| assert_eq!(other.read(cx).handed_over(), Some("A code")));
}

#[gpui_kit::test]
fn a_chosen_address_says_so_and_the_tabs_own_opening_does_not(cx: &mut TestAppContext) {
    let (tab, _, cx) = open(cx);
    let typed = Rc::new(RefCell::new(0));
    let into = typed.clone();
    cx.update(|_, cx| {
        cx.subscribe(&tab, move |_, event: &TabEvent, _| {
            if matches!(event, TabEvent::Typed) {
                *into.borrow_mut() += 1;
            }
        })
        .detach();
    });
    // A pop-up, a kept tab or "Try again" open an address without the person choosing one.
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.open("http://localhost:1/", window, cx)));
    assert_eq!(*typed.borrow(), 0);
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.focus_address(window, cx)));
    cx.simulate_input("localhost:2");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(*typed.borrow(), 1);
}

#[gpui_kit::test]
fn a_tablet_has_its_status_bar(cx: &mut TestAppContext) {
    let (tab, fake, cx) = open(cx);
    loaded(&fake, cx);
    assert!(!shown(cx, "status-bar"));
    cx.update(|_, cx| tab.update(cx, |tab, cx| tab.show_as(Device::by_id("tablet"), cx)));
    cx.run_until_parked();
    // The tab is measured on one frame and lays the device out on the next.
    shown(cx, "status-bar");
    cx.run_until_parked();
    assert!(shown(cx, "status-bar"));
}
