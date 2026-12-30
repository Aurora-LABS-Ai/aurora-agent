//! The Modal card against a made-up host.

use aurora_models::sample::{self, Db};
use aurora_models::Models;
use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::{AppContext as _, TestAppContext};
use serde_json::json;

use super::ModalCard;

#[gpui_kit::test]
fn switching_restores_a_saved_workspace_and_files_no_unproven_token(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let key = "maya--ep-kimi-k3-server.us-west.modal.direct";
    let (host, _) = sample::host(Db {
        providers: vec![sample::provider(
            "modal",
            "Modal",
            "wk-maya.ws-made-up",
            false,
        )],
        models: vec![sample::model("modal", key, 0)],
        ..Db::default()
    });
    host.answer(
        "modal_cli_status",
        json!({"installed": false, "profiles": []}),
    )
    .answer(
        "modal_workspaces",
        json!({"saved": [
            {"workspace": "ali", "region": "eu-west", "endpointCount": 1},
            {"workspace": "maya", "region": "us-west", "endpointCount": 1}]}),
    )
    .answer("modal_save_workspace", json!(null))
    .answer(
        "modal_use_workspace",
        json!({"workspace": "ali", "token": "wk-ali.ws-made-up",
            "region": "eu-west", "models": [{"modelKey": "ali--ep-glm-server.eu-west.modal.direct",
            "label": "GLM", "enabled": true}]}),
    );
    let models = Models::new(host.clone());
    let shared = models.clone();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let card = cx.new(|cx| ModalCard::new(shared, "modal".into(), false, window, cx));
        made = Some(card.clone());
        Root::new(card, window, cx)
    });
    let card = made.unwrap();
    cx.update(|_, cx| {
        cx.spawn({
            let models = models.clone();
            async move |_| models.load().await.expect("loads")
        })
        .detach()
    });
    cx.run_until_parked();
    // A token typed here has not been proven to be maya's.
    cx.update(|_, cx| card.update(cx, |card, _| card.verified = "wk-other".into()));
    cx.update(|window, cx| card.update(cx, |card, cx| card.switch_to("ali".into(), window, cx)));
    cx.run_until_parked();

    let calls = host.calls();
    let left = calls
        .iter()
        .find(|call| call.command == "modal_save_workspace")
        .expect("what was shown is kept");
    assert_eq!(left.args["workspace"], "maya");
    assert_eq!(left.args["token"], "");
    models.read(|s| {
        let row = s.provider("modal").unwrap();
        assert_eq!(row.api_key, "wk-ali.ws-made-up");
        assert_eq!(row.base_url, "https://inference.eu-west.modal.direct/v1");
        assert_eq!(row.nickname.as_deref(), Some("Modal · ali"));
        let rows = s.models_of("modal");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].label.as_deref(), Some("GLM"));
    });
}
