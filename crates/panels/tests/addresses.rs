//! The New tab page's addresses: "Running" and "Recent" under a long list of
//! scripts, what a click or Enter opens, and when nothing of it is offered.

use aurora_host::FakeHost;
use aurora_panels::{Browsing, Dock, Kind, Registry, Surface, Tab};
use aurora_theme::{self as theme, Density};
use gpui_kit::component::Root;
use gpui_kit::{
    px, size, AnyView, AppContext as _, Empty, Entity, Modifiers, TestAppContext, VisualTestContext,
};
use serde_json::json;
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

type Opened = Rc<RefCell<Vec<String>>>;

fn page(
    _: &Tab,
    _: Arc<dyn aurora_host::Host>,
    _: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> AnyView {
    cx.new(|_| Empty).into()
}

fn open(
    cx: &mut TestAppContext,
    spacing: Density,
    width: f32,
    surface: Surface,
) -> (Entity<Dock>, Arc<FakeHost>, Opened, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        theme::init(cx, theme::Appearance::Dark);
        let mut settings = theme::get(cx).settings.clone();
        settings.spacing = spacing;
        theme::apply(cx, &settings);
    });
    let host = Arc::new(FakeHost::new());
    let scripts: Vec<_> = (0..30)
        .map(|i| json!({"name": format!("script-{i}"), "command": "pnpm run dev", "source": "package.json"}))
        .collect();
    let long = "a-very-long-server-name-".repeat(8);
    let servers: Vec<_> = (0..3)
        .map(|i| {
            json!({"processId": format!("p{i}"), "name": long, "command": "pnpm dev",
                "url": format!("http://localhost:{}", 5170 + i), "answering": i != 2,
                "startedAtMs": 0})
        })
        .collect();
    host.answer("project_run_scripts", json!(scripts))
        .answer("browser_local_servers", json!(servers));
    let opened: Opened = Rc::default();
    let (source, seen, gone) = (host.clone(), opened.clone(), opened.clone());
    let made = Rc::new(RefCell::new(None));
    let slot = made.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let registry = Registry::default()
            .with_terminal(Some("D:\\demo\\orbit".into()))
            .with(Kind::Browser, page)
            .with_browsing(Browsing {
                open: Box::new(move |_, url, _, _| seen.borrow_mut().push(url.to_string())),
                closed: Box::new(move |key, _| gone.borrow_mut().push(format!("closed {key:?}"))),
                recent: Box::new(|| {
                    (0..20)
                        .map(|i| format!("https://example.com/{i}/{}", "deep/".repeat(30)))
                        .collect()
                }),
            });
        let dock = cx.new(|cx| Dock::new(source, registry, surface, cx));
        dock.update(cx, |dock, cx| dock.open(Tab::panel(Kind::New), window, cx));
        *slot.borrow_mut() = Some(dock.clone());
        Root::new(dock, window, cx)
    });
    cx.simulate_resize(size(px(width), px(1600.)));
    for _ in 0..3 {
        cx.run_until_parked();
    }
    let dock = made.borrow().clone().unwrap();
    (dock, host, opened, cx)
}

fn asked(host: &FakeHost) -> usize {
    host.calls()
        .iter()
        .filter(|c| c.command == "browser_local_servers")
        .count()
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let at = cx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
        .center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn running_and_recent(cx: &mut TestAppContext, spacing: Density, width: f32) {
    let (dock, host, opened, cx) = open(cx, spacing, width, Surface::Build);
    let scripts = cx.debug_bounds("run-scripts").expect("the scripts box");
    let row = cx.update(|_, cx| theme::get(cx).control.lg.height);
    assert!(
        scripts.size.height <= row * 7.,
        "30 scripts stay in their box: {scripts:?}"
    );
    for name in ["running-0", "running-2", "recent-5"] {
        let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not drawn"));
        assert!(at.top() > scripts.bottom() && at.right() <= px(width), "{name} {at:?}");
    }
    assert!(cx.debug_bounds("recent-6").is_none(), "six recent pages at most");

    // Read again while the page shows, and no longer once it has gone.
    let first = asked(&host);
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(asked(&host), first + 1);

    click(cx, "running-1");
    assert_eq!(*opened.borrow(), ["http://localhost:5171"]);
    let kinds = cx.update(|_, cx| dock.read(cx).tabs().map(|t| t.1.kind).collect::<Vec<_>>());
    assert_eq!(kinds, [Kind::Browser], "the New tab became the browser");
    let after = asked(&host);
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!(asked(&host), after);
}

#[gpui_kit::test]
fn narrow_compact(cx: &mut TestAppContext) {
    running_and_recent(cx, Density::Compact, 300.);
}

#[gpui_kit::test]
fn wide_normal(cx: &mut TestAppContext) {
    running_and_recent(cx, Density::Normal, 900.);
}

#[gpui_kit::test]
fn enter_opens_an_address_and_a_panel_name_opens_the_panel(cx: &mut TestAppContext) {
    let (dock, _, opened, cx) = open(cx, Density::Normal, 500., Surface::Build);
    cx.simulate_input("localhost:3000");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(*opened.borrow(), ["http://localhost:3000"]);
    cx.update(|window, cx| {
        dock.update(cx, |d, cx| d.open(Tab::panel(Kind::New), window, cx));
    });
    cx.run_until_parked();
    cx.simulate_input("Terminal");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(opened.borrow().len(), 1);
    let last = cx.update(|_, cx| dock.read(cx).tabs().last().map(|t| t.1.kind));
    assert_eq!(last, Some(Kind::Terminal));
}

/// Twelve pages with long names: each is its own tab, none grows past the
/// widest a tab may be, the chosen one stays whole in the row, and closing one
/// takes only its page.
fn many_browser_tabs(cx: &mut TestAppContext, spacing: Density, width: f32) {
    let (dock, _, opened, cx) = open(cx, spacing, width, Surface::Build);
    let long = "A page whose title goes on and on about nothing in particular ".repeat(3);
    for i in 0..12 {
        cx.update(|window, cx| {
            dock.update(cx, |d, cx| d.open(Tab::panel(Kind::New), window, cx));
        });
        cx.run_until_parked();
        cx.simulate_input(&format!("localhost:{}", 3000 + i));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    }
    let pages = cx.update(|_, cx| {
        dock.read(cx)
            .tabs()
            .filter(|t| t.1.kind == Kind::Browser)
            .map(|t| (t.1.key.clone(), t.1.title.clone()))
            .collect::<Vec<_>>()
    });
    assert_eq!(pages.len(), 12, "{pages:?}");
    assert_eq!(pages[0], (String::new(), "localhost:3000".into()), "the chat's own page");
    assert_eq!(pages[11], ("user-11".into(), "localhost:3011".into()));
    assert_eq!(opened.borrow().len(), 12);

    cx.update(|_, cx| {
        dock.update(cx, |d, cx| {
            d.retitle(Kind::Browser, "user-11", &long, cx);
            // No such tab, and no name: nothing changes.
            d.retitle(Kind::Browser, "user-99", "lost", cx);
            d.retitle(Kind::Browser, "", "  ", cx);
        })
    });
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
    }
    let pill = cx.debug_bounds("Browser:user-11").expect("the chosen tab");
    let strip = cx.debug_bounds("strip").unwrap();
    assert!(pill.size.width <= theme::DOCK_TAB_MAX_WIDTH * 1.5, "{pill:?}");
    assert!(
        pill.left() >= strip.left() - px(0.5) && pill.right() <= strip.right() + px(0.5),
        "the chosen tab is whole in the row: {pill:?} in {strip:?}"
    );
    let title = cx.update(|_, cx| dock.read(cx).tabs().find(|t| t.1.key.is_empty() && t.1.kind == Kind::Browser).map(|t| t.1.title.clone()));
    assert_eq!(title.as_deref(), Some("localhost:3000"));

    // A tooltip for the name that is cut, none for one that is all there.
    let tip = |cx: &mut VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>| {
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let shown = cx.debug_bounds("tooltip-text").is_some();
        cx.simulate_mouse_move(gpui_kit::point(px(1.), px(1500.)), None, Modifiers::default());
        cx.run_until_parked();
        shown
    };
    assert!(tip(cx, pill.center() - gpui_kit::point(px(20.), px(0.))), "a cut name");
    if width > 800. {
        cx.update(|window, cx| {
            dock.update(cx, |d, cx| {
                d.retitle(Kind::Browser, "user-11", "Docs", cx);
                window.refresh();
            })
        });
        cx.run_until_parked();
        let short = cx.debug_bounds("Browser:user-11").unwrap();
        assert!(!tip(cx, short.center() - gpui_kit::point(px(10.), px(0.))), "a whole name");
    }

    // Opening the agent's page again keeps its name.
    cx.update(|window, cx| {
        dock.update(cx, |d, cx| d.open(Tab::panel(Kind::Browser), window, cx));
    });
    let kept = cx.update(|_, cx| {
        let d = dock.read(cx);
        let active = d.active();
        d.tabs().find(|t| Some(t.0) == active).map(|t| t.1.title.clone())
    });
    assert_eq!(kept.as_deref(), Some("localhost:3000"));

    let id = cx.update(|_, cx| dock.read(cx).tabs().find(|t| t.1.key == "user-3").unwrap().0);
    cx.update(|window, cx| dock.update(cx, |d, cx| d.close(id, window, cx)));
    cx.run_until_parked();
    assert_eq!(opened.borrow().last().map(String::as_str), Some("closed \"user-3\""));
    let left = cx.update(|_, cx| dock.read(cx).tabs().filter(|t| t.1.kind == Kind::Browser).count());
    assert_eq!(left, 11);
}

#[gpui_kit::test]
fn many_browser_tabs_narrow(cx: &mut TestAppContext) {
    many_browser_tabs(cx, Density::Compact, 300.);
}

#[gpui_kit::test]
fn many_browser_tabs_wide(cx: &mut TestAppContext) {
    many_browser_tabs(cx, Density::Normal, 1200.);
}

#[gpui_kit::test]
fn aurora_chat_offers_no_addresses(cx: &mut TestAppContext) {
    let (_, host, _, cx) = open(cx, Density::Normal, 500., Surface::Chat);
    assert!(cx.debug_bounds("running-0").is_none() && cx.debug_bounds("recent-0").is_none());
    assert_eq!(asked(&host), 0);
}
