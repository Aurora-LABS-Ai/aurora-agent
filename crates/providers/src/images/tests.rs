//! The picture provider page against a made-up host.

use aurora_models::sample::{self, Db};
use aurora_models::Models;
use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::{AppContext as _, TestAppContext};

use super::ImagePage;

#[gpui_kit::test]
fn a_typed_model_is_saved_once_and_a_shipped_provider_stays(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let (host, _) = sample::host(Db::default());
    let models = Models::new(host);
    let loading = models.clone();
    cx.update(|cx| {
        cx.spawn(async move |_| loading.load().await.expect("loads"))
            .detach()
    });
    cx.run_until_parked();
    let shared = models.clone();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|cx| ImagePage::new(shared, "img-a6api".into(), window, cx));
        made = Some(page.clone());
        Root::new(page, window, cx)
    });
    let page = made.unwrap();
    for _ in 0..2 {
        cx.update(|_, cx| page.update(cx, |page, cx| page.add_model(" made-up-image ".into(), cx)));
        cx.run_until_parked();
    }
    cx.update(|_, cx| page.update(cx, |page, cx| page.delete(cx)));
    cx.run_until_parked();

    models.read(|s| {
        let row = s
            .images
            .iter()
            .find(|p| p.id == "img-a6api")
            .expect("a shipped provider is never deleted");
        assert_eq!(row.models.len(), 1);
        assert_eq!(row.models[0].id, "img-a6api:made-up-image");
    });
}
