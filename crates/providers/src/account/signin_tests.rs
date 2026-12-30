//! The sign-ins' states, walked with made-up answers: no account is read and no
//! page is opened.

use std::sync::Arc;

use aurora_host::{FakeHost, Host};
use aurora_models::sample::{self, Db};
use aurora_models::Models;
use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use serde_json::json;

use super::sign_in_page;
use super::signin::{SignInCard, State};
use super::signin_view::Kind;

fn card<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<FakeHost>,
    kind: Kind,
) -> (Entity<SignInCard>, &'a mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let models = Models::new(host.clone() as Arc<dyn Host>);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let card = cx.new(|cx| SignInCard::new(models, "p".into(), kind, false, window, cx));
        made = Some(card.clone());
        Root::new(card, window, cx)
    });
    cx.run_until_parked();
    (made.expect("a card"), cx)
}

fn made_up() -> Arc<FakeHost> {
    sample::host(Db::default()).0
}

fn called(host: &FakeHost, command: &str) -> usize {
    host.calls().iter().filter(|c| c.command == command).count()
}

#[gpui_kit::test]
fn signed_out_waiting_and_cancelled(cx: &mut TestAppContext) {
    let host = made_up();
    host.answer("antigravity_auth_status", json!({"signedIn": false}))
        .answer(
            "antigravity_auth_login_begin",
            json!("https://accounts.google.com/o/oauth2/v2/auth?state=made-up"),
        )
        .fail("antigravity_auth_login_wait", "The sign-in timed out.")
        .answer("antigravity_auth_cancel_login", json!(null));
    let (card, cx) = card(cx, &host, Kind::Antigravity);
    card.read_with(cx, |card, _| assert!(matches!(card.state, State::SignedOut)));
    card.update(cx, |card, cx| card.sign_in(cx));
    cx.run_until_parked();
    // The wait answered, so the link is gone and the reason is said.
    card.read_with(cx, |card, _| {
        assert_eq!(card.link, None);
        assert_eq!(card.error.as_deref(), Some("The sign-in timed out."));
    });
    card.update(cx, |card, cx| card.cancel(cx));
    cx.run_until_parked();
    assert_eq!(called(&host, "antigravity_auth_cancel_login"), 1);
    assert_eq!(called(&host, "claude_code_auth_cancel"), 0);
}

#[gpui_kit::test]
fn a_link_that_is_not_the_providers_own_is_never_opened(cx: &mut TestAppContext) {
    let host = made_up();
    host.answer("antigravity_auth_status", json!({"signedIn": false}))
        .answer("antigravity_auth_login_begin", json!("https://accounts.google.com.made.up/x"));
    let (card, cx) = card(cx, &host, Kind::Antigravity);
    card.update(cx, |card, cx| card.sign_in(cx));
    cx.run_until_parked();
    card.read_with(cx, |card, _| assert_eq!(card.error.as_deref(), Some(sign_in_page::REFUSED)));
    assert_eq!(called(&host, "antigravity_auth_login_wait"), 0);
    assert_eq!(cx.opened_url(), None);
}

#[gpui_kit::test]
fn signed_in_reads_accounts_and_usage_and_a_failed_read_is_said(cx: &mut TestAppContext) {
    let host = made_up();
    host.answer("claude_code_auth_status", json!({"signedIn": true, "canInfer": false}))
        .answer("claude_code_accounts_list", json!([{"id": "1"}, {"id": "2"}]))
        .fail("claude_code_usage_get", "offline");
    let (card, cx) = card(cx, &host, Kind::ClaudeCode);
    cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
    card.read_with(cx, |card, _| {
        assert!(matches!(card.state, State::Ready(_)));
        assert!(matches!(&card.usage, Some(Err(e)) if e == "offline"));
        assert_eq!(card.accounts.as_array().map(Vec::len), Some(2));
    });
}

/// The request may have landed although no answer came: asking again must not
/// spend a second reset.
#[gpui_kit::test]
fn an_unanswered_reset_is_tried_again_under_the_same_name(cx: &mut TestAppContext) {
    let host = made_up();
    host.answer("codex_auth_status", json!({"signedIn": false}))
        .fail("codex_reset_use", "no answer");
    let (card, cx) = card(cx, &host, Kind::Codex);
    let sent = json!({"accountId": "a", "creditId": "r", "requestId": "made-up-1"});
    card.update(cx, |card, cx| card.spend_reset(sent.clone(), cx));
    cx.run_until_parked();
    card.update(cx, |card, cx| card.retry_reset(cx));
    cx.run_until_parked();
    let asked: Vec<_> = host
        .calls()
        .into_iter()
        .filter(|c| c.command == "codex_reset_use")
        .map(|c| c.args)
        .collect();
    assert_eq!(asked, [sent.clone(), sent]);
}

#[gpui_kit::test]
fn a_status_that_cannot_be_read_is_not_taken_for_signed_out(cx: &mut TestAppContext) {
    let host = made_up();
    host.fail("codex_auth_status", "offline");
    let (card, cx) = card(cx, &host, Kind::Codex);
    card.read_with(cx, |card, _| assert!(matches!(&card.state, State::Failed(e) if e == "offline")));
}
