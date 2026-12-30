//! The context ring: its figures from the saved chat and from a running reply.

use std::sync::Arc;

use aurora_composer::{Composer, ContextRing};
use aurora_host::Host;
use aurora_models::{sample, Models};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    div,px, size, AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _,
    Render, Styled as _, TestAppContext, Window,
};
use serde_json::json;

/// The ring at the top right, as in the chat header.
struct Stage(Entity<Composer>, Entity<ContextRing>);

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .justify_between()
            .size_full()
            .child(div().flex().justify_end().p_4().child(self.1.clone()))
            .child(self.0.clone())
    }
}

/// The card for a chat on `provider`, with a priced model, hovered open.
fn open_card(
    cx: &mut TestAppContext,
    provider: &str,
) -> (Arc<aurora_host::FakeHost>, gpui_kit::Entity<ContextRing>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let mut db = sample::Db::default();
    db.providers = vec![sample::provider(provider, "Acme", "sk-made-up", true)];
    let mut model = sample::model(provider, "one", 0);
    model["priceCacheMissPerMtok"] = json!(1.0);
    model["priceOutputPerMtok"] = json!(10.0);
    db.models = vec![model];
    db.settings.insert("selectedModel".into(), json!(format!("{provider}:one")));
    let (host, _db) = sample::host(db);
    let group = json!([{ "model": format!("{provider}:one"), "inputTokens": 1_000_000,
        "outputTokens": 100_000, "requests": 2 }]);
    host.answer("thread_usage_breakdown", json!({ "lastTurn": group, "byModel": group }));
    host.answer("native_context", json!({ "used": 10 }));
    host.answer(
        "codex_usage_get",
        json!({ "primary": { "usedPercent": 40, "windowMinutes": 300 } }),
    );
    host.answer("claude_code_usage_get", json!({ "plan": "max", "fiveHour": { "usedPercent": 10 } }));
    host.answer(
        "antigravity_quota_get",
        json!({ "groups": [{ "name": "Gemini Models", "buckets": [{ "window": "weekly", "remainingPercent": 70 }] }] }),
    );
    let given = host.clone();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let host: Arc<dyn Host> = given;
        let models = Models::new(host.clone());
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(window, cx);
            composer.set_models(models.clone(), host.clone(), window, cx);
            composer.set_chat(Some("chat-1".into()), None, None, cx);
            composer
        });
        let ring = composer
            .update(cx, |c, cx| c.context_ring(models, host, cx))
            .expect("the models are set");
        made = Some(ring.clone());
        Stage(composer, ring)
    });
    cx.simulate_resize(size(px(1000.), px(900.)));
    cx.run_until_parked();
    let at = cx.debug_bounds("context-ring").expect("ring").center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.run_until_parked();
    (host, made.expect("ring"), cx.clone())
}

#[gpui_kit::test]
fn the_card_shows_the_cost_and_the_chats_own_plan(cx: &mut TestAppContext) {
    let (host, _, mut cx) = open_card(cx, "codex");
    assert!(cx.debug_bounds("ring-cost").is_some());
    assert!(cx.debug_bounds("ring-plan").is_some());
    assert!(cx.debug_bounds("ring-plan-fill").unwrap().size.width > px(0.));
    let asked: Vec<String> = host.calls().into_iter().map(|c| c.command).collect();
    assert_eq!(asked.iter().filter(|c| *c == "codex_usage_get").count(), 1);
}

/// Alvan, 2026-12-24: "1.4M in · 10.0K out" ran out of the card's right edge.
#[gpui_kit::test]
fn no_number_leaves_the_card_however_large(cx: &mut TestAppContext) {
    let (host, ring, mut cx) = open_card(cx, "codex");
    let group = json!([{ "model": "codex:one", "inputTokens": 946_300_000_u64,
        "outputTokens": 120_400_000, "requests": 12_345 }]);
    host.answer("thread_usage_breakdown", json!({ "lastTurn": group, "byModel": group }));
    cx.update(|_, cx| ring.update(cx, |ring, cx| ring.show(cx)));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    let card = cx.debug_bounds("context-card").expect("open");
    for name in [
        "ring-value-Last turn",
        "ring-value-This chat",
        "ring-value-fresh input",
        "ring-value-output",
    ] {
        let value = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not drawn"));
        assert!(
            value.left() > card.left() && value.right() < card.right(),
            "{name} leaves the card: {value:?} in {card:?}"
        );
    }
}

/// Paid by the request there is no plan, so the card ends with the costs and says
/// nothing about limits (Alvan, 2026-12-29, on a Verda chat).
#[gpui_kit::test]
fn a_chat_paid_by_the_request_ends_with_its_costs(cx: &mut TestAppContext) {
    for provider in ["verda", "my-gateway"] {
        let (host, _, mut cx) = open_card(cx, provider);
        let card = cx.debug_bounds("context-card").expect("open");
        let costs = cx.debug_bounds("ring-cost").expect("costs");
        assert!(cx.debug_bounds("ring-plan").is_none(), "{provider}");
        assert!(card.bottom() - costs.bottom() < px(20.), "{provider}: something stands under the costs");
        assert!(!host.calls().iter().any(|call| call.command.starts_with("verda")), "{provider}");
    }
}

/// Alvan, 2026-12-29: "fully unlock for all providers".
#[gpui_kit::test]
fn a_signed_in_account_shows_its_limits(cx: &mut TestAppContext) {
    for (provider, command) in
        [("claude-code", "claude_code_usage_get"), ("antigravity", "antigravity_quota_get")]
    {
        let (host, _, mut cx) = open_card(cx, provider);
        assert!(cx.debug_bounds("ring-plan").is_some(), "{provider}");
        assert_eq!(host.calls().iter().filter(|call| call.command == command).count(), 1, "{provider}");
    }
}

#[gpui_kit::test]
fn hovering_the_ring_shows_the_saved_then_the_live_figures(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let mut db = sample::Db::default();
    db.providers = vec![sample::provider("acme", "Acme", "sk-test", true)];
    db.models = vec![sample::model("acme", "acme-one", 0)];
    db.settings.insert("selectedModel".into(), json!("acme:acme-one"));
    let (host, _db) = sample::host(db);
    host.answer("native_context", json!({ "used": 50_000, "cacheRead": 40_000, "cacheWrite": 1, "input": 2 }));
    host.answer(
        "thread_usage_breakdown",
        json!({ "lastTurn": [{ "inputTokens": 10, "outputTokens": 5, "requests": 1 }],
                "byModel": [{ "inputTokens": 100, "outputTokens": 50, "requests": 3 }] }),
    );
    let given = host.clone();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let host: Arc<dyn Host> = given;
        let models = Models::new(host.clone());
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(window, cx);
            composer.set_models(models.clone(), host.clone(), window, cx);
            composer.set_chat(Some("chat-1".into()), None, None, cx);
            composer
        });
        let ring = composer
            .update(cx, |c, cx| c.context_ring(models, host, cx))
            .expect("the models are set");
        made = Some(composer.clone());
        Stage(composer, ring)
    });
    cx.simulate_resize(size(px(1000.), px(900.)));
    cx.run_until_parked();
    let composer = made.expect("composer");
    assert!(cx.debug_bounds("context-card").is_none());

    let ring = cx.debug_bounds("context-ring").expect("ring").center();
    cx.simulate_mouse_move(ring, None, Modifiers::default());
    cx.run_until_parked();
    let card = cx.debug_bounds("context-card").expect("hover opens the card");
    assert!(card.right() <= px(1000.) && card.left() >= px(0.), "on screen: {card:?}");
    assert!(card.top() > ring.y, "below the header");

    // Across to the card: it stays.
    cx.simulate_mouse_move(card.center(), None, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("context-card").is_some());

    assert!(cx.debug_bounds("ring-value-Last turn").is_some());
    cx.update(|_, cx| composer.update(cx, |c, cx| c.set_state(true, true, cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("ring-value-Last turn").is_none());
    assert!(cx.debug_bounds("ring-value-This turn").is_some());
    let old = cx.debug_bounds("ring-context-fill").unwrap().size.width;
    let reads = || host.calls().iter().filter(|c| c.command == "thread_usage_breakdown").count();
    let before = reads();
    host.emit("native_usage", json!({ "threadId": "chat-1", "used": 100_000,
        "cacheRead": 75_000, "cacheWrite": 5_000, "input": 20_000 }));
    cx.run_until_parked();
    assert!(reads() > before);
    assert!(cx.debug_bounds("ring-context-fill").unwrap().size.width > old);
    let cached = cx.debug_bounds("ring-bar-cached").unwrap().size.width;
    let fresh = cx.debug_bounds("ring-bar-fresh").unwrap().size.width;
    assert!((cached - fresh * 3.75).abs() < px(4.));
    host.emit("native_usage", json!({ "threadId": "chat-1", "used": 10_000, "estimated": true }));
    cx.run_until_parked();
    assert!(cx.debug_bounds("ring-value-Cache hit").is_none());
    cx.update(|_, cx| composer.update(cx, |c, cx| c.set_state(true, false, cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("ring-value-Last turn").is_some());
    assert!(cx.debug_bounds("ring-value-This turn").is_none());
    assert!(cx.debug_bounds("context-card").is_some());

    cx.simulate_mouse_move(gpui_kit::point(px(5.), px(500.)), None, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("context-card").is_none(), "leaving closes it");
}

#[gpui_kit::test]
fn leaving_the_window_puts_the_card_away(cx: &mut TestAppContext) {
    let (_, _, mut cx) = open_card(cx, "codex");
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let at = cx.debug_bounds("context-ring").expect("ring").center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("ring-cost").is_some(), "hovered, in the window");
    cx.deactivate_window();
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("ring-cost").is_none());
}
