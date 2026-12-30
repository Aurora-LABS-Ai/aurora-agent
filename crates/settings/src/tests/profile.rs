use std::sync::{Arc, Mutex};

use aurora_host::FakeHost;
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
    assert!(f.row(PAGE, "Requests").is_some());
}

#[gpui_kit::test]
fn a_column_sorts_a_row_opens_and_the_year_is_a_calendar(cx: &mut TestAppContext) {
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

    // The year draws (the harness cannot see its cells; see the pictures).
    f.pick("profile-range", 2);
    assert_eq!(profile.read_with(f.cx, |p, _| p.range), Range::Year);
}

#[gpui_kit::test]
fn a_first_read_that_fails_says_why(cx: &mut TestAppContext) {
    let (host, db) = used(database());
    host.fail("usage_stats_get", "ledger is locked");
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    let (problem, _) = f.row(PAGE, "Usage").unwrap();
    assert_eq!(
        problem.as_deref(),
        Some("Usage stats are unavailable right now: ledger is locked")
    );
}
