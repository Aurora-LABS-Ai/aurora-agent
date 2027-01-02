use std::sync::{Arc, Mutex};

use aurora_host::FakeHost;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::TestAppContext;
use serde_json::{json, Value};

use super::{database, engine, open_on, Db};
use crate::pages::profile::data::Range;
use crate::PageId;

const PAGE: PageId = PageId::Profile;

fn used(db: Db) -> (Arc<FakeHost>, Arc<Mutex<Db>>) {
    let (host, db) = engine(db);
    host.answer(
        "usage_stats_get",
        json!({ "userName": "Sam", "totalRequests": 3, "totalThreads": 1,
                "days": [{ "date": "2026-01-02", "inputTokens": 10, "outputTokens": 2, "turns": 3 }],
                "hourOfWeek": vec![vec![1; 24]; 7] }),
    );
    (host, db)
}

#[gpui_kit::test]
fn it_only_reads_and_follows_new_usage(cx: &mut TestAppContext) {
    let (host, db) = used(database());
    let mut f = open_on(host, db, None, cx);
    assert!(f.calls("usage_stats_get").is_empty(), "read when looked at");
    f.show(PAGE, "");
    assert_eq!(f.calls("usage_stats_get").len(), 1);
    assert_eq!(f.writes(), Vec::<String>::new());
    f.host.emit("usage-updated", Value::Null);
    f.cx.run_until_parked();
    assert_eq!(f.calls("usage_stats_get").len(), 2);
    let profile = f.page.read_with(f.cx, |page, _| page.profile.clone());
    assert!(profile.read_with(f.cx, |p, _| p.read()));
    assert_eq!(profile.read_with(f.cx, |p, _| p.problem()), None);
    // It is a board, not rows: the page has none to search or list.
    assert!(f.row(PAGE, "Requests").is_none());
}

/// The date `back` days ago, as the ledger writes it.
fn day(back: i64) -> String {
    (chrono::Local::now().date_naive() - chrono::Duration::days(back))
        .format("%Y-%m-%d")
        .to_string()
}

#[gpui_kit::test]
fn the_board_draws_with_usage_in_every_panel(cx: &mut TestAppContext) {
    let (host, db) = used(database());
    host.answer(
        "usage_stats_get",
        json!({ "userName": "A name far too long to fit beside the button that copies the picture",
                "totalRequests": 40, "totalThreads": 2,
                "lifetimeInputTokens": 9_000, "lifetimeOutputTokens": 1_000,
                "lifetimeCacheReadTokens": 30_000,
                "unattributed": { "requests": 3, "tokens": 2_000 },
                "cost": { "usd": 1.5, "pricedRequests": 4 },
                "topTools": [{ "name": "grep", "count": 9 }],
                "models": [{ "model": "swift-1", "providers": ["gone"], "requests": 4,
                             "tokens": 500, "inputTokens": 400, "outputTokens": 100,
                             "costUsd": 1.5, "pricedRequests": 4 }],
                "requestsByProvider": [{ "providerId": "gone", "requests": 4 }],
                // Today and the day before, so every range has a line to draw.
                "days": [{ "date": day(1), "inputTokens": 40, "outputTokens": 4, "turns": 9 },
                         { "date": day(0), "inputTokens": 10, "outputTokens": 2, "turns": 3 }],
                "hourOfWeek": vec![vec![2; 24]; 7] }),
    );
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    f.cx.update(|window, cx| window.render_frame(cx));
    // Pointing at the chart draws its crosshair and what the day held.
    let chart = f.cx.debug_bounds("profile-chart").expect("the chart is drawn");
    assert!(chart.size.height > gpui_kit::px(100.), "{chart:?}");
    for across in [0.25, 0.5, 0.98] {
        let at = gpui_kit::point(chart.left() + chart.size.width * across, chart.center().y);
        f.cx.simulate_mouse_move(at, None, gpui_kit::Modifiers::default());
        f.cx.update(|window, cx| window.render_frame(cx));
    }
    // A click takes the keys to it, and the arrows read it slot by slot.
    f.cx.simulate_click(chart.center(), gpui_kit::Modifiers::default());
    f.cx.simulate_keystrokes("left left home end");
    f.cx.update(|window, cx| window.render_frame(cx));
    // The other figure and the other ranges draw too.
    f.pick("profile-metric", 2);
    f.pick("profile-range", 1);
    f.pick("profile-range", 2);
    f.pick("profile-list", 3);
    f.pick("profile-list", 1);
}

/// A person who has used nothing yet gets sentences, not empty charts.
#[gpui_kit::test]
fn the_board_draws_with_no_usage_at_all(cx: &mut TestAppContext) {
    let (host, db) = used(database());
    host.answer("usage_stats_get", json!({}));
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    f.cx.update(|window, cx| window.render_frame(cx));
    let profile = f.page.read_with(f.cx, |page, _| page.profile.clone());
    assert!(profile.read_with(f.cx, |p, _| p.read()));
}

#[gpui_kit::test]
fn a_column_sorts_a_row_opens_and_the_year_draws(cx: &mut TestAppContext) {
    let (host, db) = used(database());
    host.answer(
        "usage_stats_get",
        json!({ "totalRequests": 12,
                "topTools": [{ "name": "grep", "count": 9 }, { "name": "file_read", "count": 3 }],
                "projects": [
                    { "root": "C:\\work\\a", "surface": "build", "requests": 2, "tokens": 900 },
                    { "root": "C:\\work\\b", "surface": "build", "requests": 8, "tokens": 100 },
                ],
                "models": [{ "model": "swift-1", "providers": ["acme"], "requests": 4,
                             "tokens": 500, "inputTokens": 400, "outputTokens": 100 }],
                "days": [{ "date": "2026-01-02", "turns": 3 }],
                "hourOfWeek": vec![vec![1; 24]; 7] }),
    );
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    let page = f.page.clone();
    let profile = page.read_with(f.cx, |page, _| page.profile.clone());

    // A model's row opens in place and closes again.
    f.click(("usage-row", 0usize));
    assert!(profile.read_with(f.cx, |p, _| p.open.is_some()));
    f.click(("usage-row", 0usize));
    assert!(profile.read_with(f.cx, |p, _| p.open.is_none()));

    // The sorted column turns around when chosen again; another starts largest first.
    f.click(("sort", 0usize));
    assert_eq!(profile.read_with(f.cx, |p, _| p.sort), Some((0, true)));
    f.click(("sort", 2usize));
    assert_eq!(profile.read_with(f.cx, |p, _| p.sort), Some((2, false)));

    // The year draws (the harness cannot see its line; see the pictures).
    f.pick("profile-range", 2);
    assert_eq!(profile.read_with(f.cx, |p, _| p.range), Range::Year);
}

#[gpui_kit::test]
fn a_first_read_that_fails_says_why(cx: &mut TestAppContext) {
    let (host, db) = used(database());
    host.fail("usage_stats_get", "ledger is locked");
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    let profile = f.page.read_with(f.cx, |page, _| page.profile.clone());
    assert_eq!(
        profile.read_with(f.cx, |p, _| p.problem()).as_deref(),
        Some("Usage stats are unavailable right now: ledger is locked")
    );

    // "Try again" reads once more, and the board takes the sentence's place.
    f.host.answer("usage_stats_get", json!({ "totalRequests": 1 }));
    f.click("profile-retry");
    assert!(profile.read_with(f.cx, |p, _| p.read()));
    assert_eq!(profile.read_with(f.cx, |p, _| p.problem()), None);

    // A later read that fails keeps what is shown and says so above it.
    f.host.fail("usage_stats_get", "ledger is locked");
    f.host.emit("usage-updated", Value::Null);
    f.cx.run_until_parked();
    assert_eq!(
        profile.read_with(f.cx, |p, _| p.problem()).as_deref(),
        Some("Couldn't refresh usage stats: ledger is locked. Showing the last read.")
    );
    f.cx.update(|window, cx| window.render_frame(cx));
}
