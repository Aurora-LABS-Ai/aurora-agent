//! The "Add" button on the overview (`addMenu` in `ProvidersPage.tsx`).

use aurora_models::Provider;
use aurora_ui as ui;
use aurora_ui::menu::{self, DropdownMenu as _};
use gpui_kit::*;

use crate::page::ProvidersPage;

/// What a provider of the user's own starts as.
fn blank() -> Provider {
    Provider {
        name: "New provider".into(),
        context_window: 262_000,
        max_output_tokens: 64_000,
        supports_tool_stream: true,
        provider_type: Some("openai".into()),
        requires_api_key: true,
        enabled: true,
        ..Provider::default()
    }
}

pub fn button(page: WeakEntity<ProvidersPage>, cx: &App) -> impl IntoElement {
    ui::button("add-provider", "Add provider", ui::ButtonKind::Primary, cx)
        .icon(menu::icon(ui::Name::Plus))
        .dropdown_menu(move |list, _, _| {
            let page = page.clone();
            let pictures = page.clone();
            list.item(
                menu::act(ui::Name::Providers, "Custom provider").on_click(
                    move |_, window, cx| {
                        // Ignored: the page was closed.
                        let _ = page.update(cx, |page, cx| page.add_custom(blank(), window, cx));
                    },
                ),
            )
            .item(menu::act(ui::Name::Image, "Image provider").on_click(
                move |_, window, cx| {
                    // Ignored: the page was closed.
                    let _ = pictures.update(cx, |page, cx| page.add_image(window, cx));
                },
            ))
        })
}
