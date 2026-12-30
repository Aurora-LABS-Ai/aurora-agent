//! The list: every provider as a tile, grouped by category, the picture
//! providers after them, with search and the attention filter.

use aurora_theme::{Role, TextRole};
use aurora_models::images::ImageProvider;
use aurora_models::{order, Provider};
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::brand::{self, AvatarSize, Who};
use gpui_kit::*;

use super::{dot_of, who, ProvidersPage};
use crate::parts::{self, Dot};

/// A tile's one line, truthful about why it cannot be used yet.
fn tile_line(provider: &Provider, models: usize) -> String {
    if !provider.enabled {
        "Disabled".into()
    } else if !provider.is_ready() {
        "No key".into()
    } else {
        format!("{models} {}", if models == 1 { "model" } else { "models" })
    }
}

/// A picture provider's line on the overview.
fn image_line(provider: &ImageProvider) -> String {
    let count = provider.models.len();
    if !provider.enabled {
        "Disabled".into()
    } else if !provider.is_ready() {
        "Needs an address and a key".into()
    } else if count == 1 {
        "1 model".into()
    } else {
        format!("{count} models")
    }
}

/// The frame both kinds of tile share; the click opens the page of `id`.
fn frame(id: &str, cx: &mut Context<ProvidersPage>) -> Stateful<Div> {
    let t = theme::get(cx);
    let color = t.color;
    let id = id.to_string();
    div()
        .id(SharedString::from(format!("tile-{id}")))
        .flex()
        .items_center()
        .gap(t.space.s2h)
        .min_w_0()
        .p(t.space.s3)
        .rounded(t.radius.lg)
        .border(theme::stroke::HAIRLINE)
        .border_color(color.card_line)
        .bg(color.card)
        .shadow(t.shadow.card.clone())
        .cursor_pointer()
        .hover(move |s| s.bg(color.hover).border_color(color.outline_strong))
        // A card has a fill of its own: the press is laid over it.
        .active(move |s| s.bg(color.card.blend(color.press)))
        .tab_index(0)
        .focus_visible(move |s| s.border_color(color.focus))
        .on_click(cx.listener(move |this, _, window, cx| this.open(&id, window, cx)))
}

/// The name over its one line.
fn words(name: String, line: String, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(div().truncate().text_role(Role::Strong, cx).child(name))
        .child(parts::muted(line, cx).truncate())
}

impl ProvidersPage {
    fn tile(&self, provider: &Provider, models: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        frame(&provider.id, cx)
            .child(brand::avatar(who(provider), AvatarSize::Small, cx))
            .child(words(
                provider.display_name().to_string(),
                tile_line(provider, models),
                cx,
            ))
            .child(parts::dot(dot_of(provider), cx))
    }

    fn image_tile(&self, provider: &ImageProvider, cx: &mut Context<Self>) -> Stateful<Div> {
        let dot = if provider.is_ready() {
            Dot::Ready
        } else if provider.enabled {
            Dot::Warn
        } else {
            Dot::Off
        };
        let who = Who {
            id: &provider.id,
            name: &provider.name,
            nickname: "",
            base_url: &provider.base_url,
        };
        frame(&provider.id, cx)
            .child(brand::avatar(who, AvatarSize::Small, cx))
            .child(words(provider.name.clone(), image_line(provider), cx))
            .child(parts::dot(dot, cx))
    }

    pub(super) fn overview(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (sections, counts, total, ready, attention) = self.models.read(|s| {
            let rows = order::grouped(s.providers.iter().cloned(), |p| (p.id.clone(), p.is_custom));
            let counts: std::collections::HashMap<String, usize> = rows
                .iter()
                .map(|p| (p.id.clone(), s.models_of(&p.id).len()))
                .collect();
            let ready = rows.iter().filter(|p| p.is_ready()).count();
            let attention = rows.iter().filter(|p| p.enabled && !p.is_ready()).count()
                + s.images
                    .iter()
                    .filter(|p| p.enabled && !p.is_ready())
                    .count();
            let total = rows.len();
            (
                s.categories.sections(rows, |p| (p.id.clone(), p.is_custom)),
                counts,
                total,
                ready,
                attention,
            )
        });
        let query = self.query.read(cx).value().trim().to_lowercase();
        let t = theme::get(cx);
        let (space, color) = (t.space, t.color);
        let width = window
            .viewport_size()
            .width
            .min(theme::COLUMN_WIDTH + theme::RAIL_MAX_WIDTH);
        let columns = ((width / (theme::MENU_WIDTH * 1.2)) as u16).max(1);
        let noun = if total == 1 { "provider" } else { "providers" };
        // The heading is the page's header band; this line only counts.
        let mut line = div()
            .flex()
            .items_center()
            .gap(space.s3)
            .child(parts::muted(format!("{total} {noun} · {ready} ready"), cx));
        if attention > 0 {
            let kind = if self.attention_only {
                ui::ButtonKind::Secondary
            } else {
                ui::ButtonKind::Ghost
            };
            let tip = if self.attention_only {
                "Show every provider"
            } else {
                "Show only providers that are on but cannot be called"
            };
            line = line.child(
                ui::button(
                    "attention",
                    format!("Needs attention {attention}"),
                    kind,
                    cx,
                )
                .tooltip(ui::tooltip_lines(tip))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.attention_only = !this.attention_only;
                    cx.notify();
                })),
            );
        }
        let mut out = div().flex().flex_col().gap(space.s4).child(line);
        let pictures: Vec<ImageProvider> = self
            .models
            .read(|s| s.images.clone())
            .into_iter()
            .filter(|p| query.is_empty() || p.name.to_lowercase().contains(&query))
            .filter(|p| !self.attention_only || (p.enabled && !p.is_ready()))
            .collect();
        let mut shown_any = false;
        for (category, rows) in sections {
            let shown: Vec<Provider> = rows
                .into_iter()
                .filter(|p| {
                    query.is_empty()
                        || p.display_name().to_lowercase().contains(&query)
                        || p.name.to_lowercase().contains(&query)
                })
                .filter(|p| !self.attention_only || (p.enabled && !p.is_ready()))
                .collect();
            if shown.is_empty() {
                continue;
            }
            shown_any = true;
            out = out.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space.s2)
                    .child(parts::hint(category.name.clone(), color.text_subtle, cx).text_role(Role::Label, cx))
                    .child(
                        div().grid().grid_cols(columns).gap(space.s2).children(
                            shown
                                .iter()
                                .map(|p| self.tile(p, counts.get(&p.id).copied().unwrap_or(0), cx)),
                        ),
                    ),
            );
        }
        if !pictures.is_empty() {
            shown_any = true;
            out = out.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space.s2)
                    .child(parts::hint("Image providers", color.text_subtle, cx).text_role(Role::Label, cx))
                    .child(
                        div()
                            .grid()
                            .grid_cols(columns)
                            .gap(space.s2)
                            .children(pictures.iter().map(|p| self.image_tile(p, cx))),
                    ),
            );
        }
        if !shown_any {
            let text = if self.attention_only && attention == 0 {
                "Nothing needs attention.".to_string()
            } else if query.is_empty() {
                "No providers to show.".to_string()
            } else {
                format!(
                    "No provider matches “{}”.",
                    self.query.read(cx).value().trim()
                )
            };
            out = out.child(parts::muted(text, cx));
        }
        out
    }
}
