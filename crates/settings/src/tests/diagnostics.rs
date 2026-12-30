use std::sync::{Arc, Mutex};

use aurora_host::FakeHost;
use gpui_kit::TestAppContext;
use serde_json::{json, Value};

use super::{database, engine, open_on, Db};
use crate::PageId;

const PAGE: PageId = PageId::Diagnostics;

fn logged(db: Db) -> (Arc<FakeHost>, Arc<Mutex<Db>>) {
    let (host, db) = engine(db);
    host.answer(
        "logs_recent",
        json!({ "path": "C:/logs/aurora.log", "bytes": 900, "truncated": false, "has_backup": false,
                "entries": [
                    { "at": "2026-12-23T10:00:00Z", "level": "INFO", "component": "startup", "message": "up" },
                    { "at": "2026-12-23T10:01:00Z", "level": "ERROR", "component": "api", "message": "no reply" },
                ] }),
    );
    host.answer(
        "aurora_issues_read",
        json!({ "path": "C:/logs/aurora-issues.md", "exists": true, "content": "## now\nbroke" }),
    );
    host.answer("logs_clear", Value::Null);
    host.answer("aurora_issues_clear", Value::Null);
    (host, db)
}

/// The one table of text: a larger `Name` grows what is a name, and nothing
/// that is a time.
#[gpui_kit::test]
fn a_larger_name_role_grows_names_and_nothing_else(cx: &mut TestAppContext) {
    let (host, db) = logged(database());
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    let height = |f: &mut super::Fixture, at: &'static str| {
        f.cx.debug_bounds(at).expect(at).size.height
    };
    let (name, time) = (height(&mut f, "diag-message"), height(&mut f, "diag-when"));
    f.cx.update(|window, cx| {
        let mut spec = aurora_theme::get(cx).roles.get(aurora_theme::Role::Name).clone();
        spec.size = gpui_kit::px(30.); // theme-exempt: the test's own size
        cx.global_mut::<aurora_theme::Theme>()
            .roles
            .set(aurora_theme::Role::Name, spec);
        window.refresh();
    });
    f.cx.run_until_parked();
    assert!(height(&mut f, "diag-message") > name * 1.5, "a name follows its role");
    assert_eq!(height(&mut f, "diag-when"), time, "a time does not");
}

#[gpui_kit::test]
fn opening_it_only_reads(cx: &mut TestAppContext) {
    let (host, db) = logged(database());
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    assert_eq!(f.calls("logs_recent"), [json!({ "limit": 300 })]);
    assert!(f.calls("logs_clear").is_empty());
    assert!(f.calls("aurora_issues_clear").is_empty());
}

#[gpui_kit::test]
fn clearing_asks_first_and_reads_again(cx: &mut TestAppContext) {
    let (host, db) = logged(database());
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    f.click("diag-clear-log");
    assert!(f.calls("logs_clear").is_empty());
    f.click("confirm-action");
    assert_eq!(f.calls("logs_clear").len(), 1);
    assert_eq!(f.calls("logs_recent").len(), 2);
}

#[gpui_kit::test]
fn a_failed_clear_says_why(cx: &mut TestAppContext) {
    let (host, db) = logged(database());
    host.fail("aurora_issues_clear", "file is in use");
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    f.click("diag-clear-issues");
    f.click("confirm-action");
    let (problem, _) = f.row(PAGE, "Clear the log").unwrap();
    assert_eq!(problem.as_deref(), Some("Could not clear the reports: file is in use"));
}

#[gpui_kit::test]
fn a_log_that_cannot_be_read_says_why(cx: &mut TestAppContext) {
    let (host, db) = logged(database());
    host.fail("logs_recent", "access denied");
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    let (problem, _) = f.row(PAGE, "Failures").unwrap();
    assert_eq!(problem.as_deref(), Some("Could not read the log: access denied"));
}

#[gpui_kit::test]
fn send_to_agent_is_shown_only_when_the_window_takes_it(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    let (host, db) = logged(database());
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    let there = |f: &mut super::Fixture| {
        f.cx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("diag-send").is_some()
        })
    };
    assert!(!there(&mut f));
    let sent = Arc::new(Mutex::new(String::new()));
    let into = sent.clone();
    let view = f.page.clone();
    f.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.on_send_to_agent(move |text, _, _| *into.lock().unwrap() = text, cx)
        })
    });
    f.cx.run_until_parked();
    f.click("diag-send");
    assert!(sent.lock().unwrap().contains("[ERROR] [api] no reply"));
}
