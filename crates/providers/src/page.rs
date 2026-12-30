//! The page: what is open and the tabs built for it (`ProvidersPage.tsx`). The
//! list is in `page/overview.rs`, one provider's page in `page/detail.rs`.

mod detail;
mod overview;

use aurora_theme::{Role, TextRole};
use std::sync::Arc;

use aurora_models::images::ImageProvider;
use aurora_models::{Models, Provider};
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::brand::Who;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::account::anthropic::{self, AnthropicCard};
use crate::account::ark::{self, ArkCard};
use crate::account::modal::{self, ModalCard};
use crate::account::plans::{Plan, PlanCard};
use crate::account::signin::SignInCard;
use crate::account::signin_view::Kind;
use crate::account::{source::Source, AccountCard};
use crate::advanced_tab::{self, AdvancedTab};
use crate::backfill;
use crate::connection::{self, ConnectionTab};
use crate::images::{Deleted, ImagePage};
use crate::models_dev::Catalog;
use crate::models_tab::{ModelTest, ModelsTab};
use crate::parts::{self, Dot};
use crate::verda::data::PROVIDER_ID as VERDA;
use crate::verda_card::VerdaCard;

fn who(provider: &Provider) -> Who<'_> {
    Who {
        id: &provider.id,
        name: &provider.name,
        nickname: provider.nickname.as_deref().unwrap_or(""),
        base_url: &provider.base_url,
    }
}

pub struct ProvidersPage {
    models: Arc<Models>,
    query: Entity<ui::InputState>,
    attention_only: bool,
    opened: Option<String>,
    /// Kept while its page is open, so a redraw does not read the accounts again.
    verda: Option<Entity<VerdaCard>>,
    loading: bool,
    error: Option<String>,
    /// Why nothing here can be changed, when the window only lets it be read.
    look_only: Option<SharedString>,
    /// Rows may be changed, but no account is read and nobody is signed in.
    accounts_off: bool,
    /// The providers whose account the owner has said yes to.
    accounts_allowed: std::collections::HashSet<String>,
    catalog: Arc<Catalog>,
    /// Remembered from one provider to the next.
    tab: SharedString,
    models_tab: Option<Entity<ModelsTab>>,
    connection: Option<Entity<ConnectionTab>>,
    account: Option<Entity<AccountCard>>,
    anthropic: Option<Entity<AnthropicCard>>,
    signin: Option<Entity<SignInCard>>,
    /// Cursor's saved list, in a window that may only look.
    cursor_saved: Option<Entity<crate::account::cursor_models::CursorModels>>,
    modal: Option<Entity<ModalCard>>,
    plan: Option<Entity<PlanCard>>,
    ark: Option<Entity<ArkCard>>,
    /// The test button for the default model, and which row it is for.
    header_test: Option<(String, Entity<ModelTest>)>,
    image: Option<Entity<ImagePage>>,
    advanced: Option<Entity<AdvancedTab>>,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

fn dot_of(provider: &Provider) -> Dot {
    if provider.is_ready() {
        Dot::Ready
    } else if provider.enabled {
        Dot::Warn
    } else {
        Dot::Off
    }
}

impl ProvidersPage {
    pub fn new(models: Arc<Models>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Search providers"));
        let typed = cx.subscribe(&query, |_, _, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::Change) {
                cx.notify();
            }
        });
        let changes = models.subscribe();
        cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut page = Self {
            models,
            query,
            attention_only: false,
            opened: None,
            verda: None,
            loading: false,
            error: None,
            look_only: None,
            accounts_off: false,
            accounts_allowed: Default::default(),
            catalog: Arc::default(),
            tab: "models".into(),
            models_tab: None,
            connection: None,
            account: None,
            anthropic: None,
            signin: None,
            cursor_saved: None,
            modal: None,
            plan: None,
            ark: None,
            header_test: None,
            image: None,
            advanced: None,
            scroll: ScrollHandle::new(),
            _subscriptions: vec![typed],
        };
        if page.models.read(|s| s.loaded) {
            page.fill_blanks(cx);
        } else {
            page.load(cx);
        }
        page
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        let models = self.models.clone();
        cx.spawn(async move |this, cx| {
            let result = models.load().await;
            // Ignored: the page was closed.
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                this.error = result.err();
                if this.error.is_none() {
                    this.fill_blanks(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The window refuses changes here (its host does): say so up front, and
    /// fill nothing in by itself.
    pub fn set_look_only(&mut self, why: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.look_only = Some(why.into());
        cx.notify();
    }

    /// The window's host refuses the account commands: their cards say that the
    /// account is not read. Rows being look-only does not do this: a card still
    /// shows its account then, and says why when something on it is pressed.
    pub fn set_accounts_off(&mut self, cx: &mut Context<Self>) {
        self.accounts_off = true;
        cx.notify();
    }

    /// Read this one provider's account although the others stay off. Its
    /// commands must be let through by the window's host too.
    pub fn allow_account(&mut self, provider_id: &str, cx: &mut Context<Self>) {
        self.accounts_allowed.insert(provider_id.to_string());
        cx.notify();
    }

    fn accounts_look_only(&self, id: &str) -> bool {
        self.accounts_off && !self.accounts_allowed.contains(id)
    }

    /// `models`, `connection` or `advanced`.
    pub fn show_tab(&mut self, tab: &str, cx: &mut Context<Self>) {
        self.tab = tab.to_string().into();
        cx.notify();
    }

    /// Opens a provider's page, scrolled to its top.
    pub fn open(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tabs();
        self.opened = Some(id.to_string());
        // A look-only window does not read the Verda accounts (they need the
        // saved cloud sign-in): the page says so where the card would be.
        self.verda = (id == VERDA && !self.accounts_look_only(id)).then(|| {
            let models = self.models.clone();
            cx.new(|cx| VerdaCard::new(models, cx))
        });
        self.cursor_saved = (id == "cursor" && self.accounts_look_only(id)).then(|| {
            let models = self.models.clone();
            cx.new(|cx| crate::account::cursor_models::CursorModels::saved(models, window, cx))
        });
        self.scroll.set_offset(Point::default());
        // Asked for before the providers are read (a link into this page):
        // the tabs are built by the first draw that has them.
        if self.models.read(|s| s.loaded) {
            self.build_tabs(window, cx);
        }
        cx.notify();
    }

    /// Lets go of everything that belonged to the page that was open.
    fn close_tabs(&mut self) {
        self.verda = None;
        self.models_tab = None;
        self.cursor_saved = None;
        self.connection = None;
        self.account = None;
        self.anthropic = None;
        self.signin = None;
        self.modal = None;
        self.plan = None;
        self.ark = None;
        self.header_test = None;
        self.image = None;
        self.advanced = None;
    }

    /// The picture provider being looked at, if it is one.
    fn opened_image(&self) -> Option<ImageProvider> {
        let id = self.opened.as_deref()?;
        self.models
            .read(|s| s.images.iter().find(|p| p.id == id).cloned())
    }

    /// The tabs take their fields from the stored row, so it has to be there.
    fn build_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.opened.clone() else {
            return;
        };
        if self.opened_image().is_some() {
            let models = self.models.clone();
            let page = cx.new(|cx| ImagePage::new(models, id.clone(), window, cx));
            let look_only = self.look_only.is_some();
            page.update(cx, |page, _| page.look_only = look_only);
            cx.subscribe(&page, |page, _, _: &Deleted, cx| page.back(cx))
                .detach();
            self.image = Some(page);
            return;
        }
        let (models, catalog) = (self.models.clone(), self.catalog.clone());
        self.models_tab =
            Some(cx.new(|cx| ModelsTab::new(models, catalog, id.to_string(), window, cx)));
        let models = self.models.clone();
        let advanced = cx.new(|cx| AdvancedTab::new(models, id.to_string(), window, cx));
        let look_only = self.look_only.is_some();
        if let Some(tab) = &self.models_tab {
            tab.update(cx, |tab, _| tab.look_only = look_only);
        }
        advanced.update(cx, |tab, _| tab.look_only = look_only);
        cx.subscribe(
            &advanced,
            |page, _, event: &advanced_tab::Event, cx| match event {
                advanced_tab::Event::Deleted => page.back(cx),
            },
        )
        .detach();
        self.advanced = Some(advanced);
        let rows_look_only = look_only;
        let look_only = self.accounts_look_only(&id);
        let source = self.models.read(|s| s.provider(&id).and_then(Source::of));
        self.account = source.map(|source| {
            let models = self.models.clone();
            cx.new(|cx| AccountCard::new(models, id.to_string(), source, look_only, cx))
        });
        let console = self.models.read(|s| {
            s.provider(&id)
                .is_some_and(|p| p.provider_type.as_deref() == Some(anthropic::TYPE))
        });
        self.anthropic = console.then(|| {
            let models = self.models.clone();
            cx.new(|cx| AnthropicCard::new(models, id.to_string(), look_only, window, cx))
        });
        let kind = self.models.read(|s| {
            s.provider(&id)
                .and_then(|p| Kind::of(p.provider_type.as_deref()))
        });
        self.signin = kind.map(|kind| {
            let models = self.models.clone();
            cx.new(|cx| SignInCard::new(models, id.to_string(), kind, look_only, window, cx))
        });
        self.plan = Plan::of(&id).map(|plan| {
            let models = self.models.clone();
            cx.new(|cx| PlanCard::new(models, id.to_string(), plan, look_only, cx))
        });
        let ark_row = self.models.read(|s| s.provider(&id).is_some_and(ark::is_ark));
        self.ark = ark_row.then(|| {
            let models = self.models.clone();
            cx.new(|cx| ArkCard::new(models, id.to_string(), look_only, cx))
        });
        self.modal = (id == modal::ID).then(|| {
            let models = self.models.clone();
            cx.new(|cx| ModalCard::new(models, id.to_string(), look_only, window, cx))
        });
        let fields = self
            .models
            .read(|s| s.provider(&id).is_some_and(connection::kind::has_fields));
        self.connection = fields.then(|| {
            let models = self.models.clone();
            let tab = cx.new(|cx| ConnectionTab::new(models, id.to_string(), window, cx));
            tab.update(cx, |tab, _| tab.look_only = rows_look_only);
            tab
        });
    }

    /// Saves the new provider and opens its page.
    pub(crate) fn add_custom(
        &mut self,
        row: Provider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let models = self.models.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = models.add_custom_provider(row).await;
            // Ignored: the page was closed.
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(id) => this.open(&id, window, cx),
                Err(error) => {
                    this.error = Some(format!("The provider was not added: {error}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Saves a new picture provider and opens its page.
    pub(crate) fn add_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let models = self.models.clone();
        let id = format!("img-{:x}", chrono::Utc::now().timestamp_millis());
        let row = ImageProvider {
            id: id.clone(),
            name: "New image provider".into(),
            api_format: "openai-images".into(),
            enabled: true,
            ..ImageProvider::default()
        };
        cx.spawn_in(window, async move |this, cx| {
            let saved = models.edit_images(move |rows| rows.push(row)).await;
            // Ignored: the page was closed.
            let _ = this.update_in(cx, |this, window, cx| match saved {
                Ok(()) => this.open(&id, window, cx),
                Err(error) => {
                    this.error = Some(format!("The image provider was not added: {error}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self.opened = None;
        self.close_tabs();
        cx.notify();
    }

    fn fill_blanks(&mut self, cx: &mut Context<Self>) {
        let (models, catalog) = (self.models.clone(), self.catalog.clone());
        cx.spawn(async move |this, cx| {
            // Asked once the window has had its say (`set_look_only`).
            if !this
                .update(cx, |page, _| page.look_only.is_none())
                .unwrap_or(false)
            {
                return;
            }
            if let Err(error) = backfill::run(models, catalog).await {
                let _ = this.update(cx, |this, cx| {
                    this.error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn set_enabled(&mut self, id: String, on: bool, cx: &mut Context<Self>) {
        let models = self.models.clone();
        cx.spawn(async move |this, cx| {
            let result = models.edit_provider(&id, move |p| p.enabled = on).await;
            let _ = this.update(cx, |this, cx| {
                this.error = result.err();
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for ProvidersPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.opened.is_some()
            && self.models_tab.is_none()
            && self.image.is_none()
            && self.models.read(|s| s.loaded)
        {
            self.build_tabs(window, cx);
        }
        let t = theme::get(cx);
        let (space, color) = (t.space, t.color);
        let ui_font = t.ui_font.clone();
        let subtle = color.text_subtle;
        let opened = self.opened.as_deref().and_then(|id| {
            self.models
                .read(|s| s.provider(id).cloned().map(|p| (p, s.models_of(id).len())))
        });
        let image = self.opened_image();
        // The band Settings and Plugins have: a small name over the title,
        // what can be done there on the right.
        let named = opened
            .as_ref()
            .map(|(provider, _)| provider.display_name().to_string())
            .or_else(|| image.as_ref().map(|image| image.name.clone()));
        let listed = named.is_none();
        let back = (!listed).then(|| {
            ui::icon_button(
                "back",
                ui::Name::ArrowLeft,
                "Back to providers",
                theme::get(cx).control.md,
                cx,
            )
            .on_click(cx.listener(|this, _, _, cx| this.back(cx)))
        });
        let (eyebrow, title) = match named {
            Some(name) => ("Providers", name),
            None => ("Aurora Agent", "Providers".to_string()),
        };
        let head = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(space.s4)
            .px(space.s5)
            .py(space.s3)
            .border_b(theme::stroke::HAIRLINE)
            .border_color(color.border)
            .children(back)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(theme::MENU_WIDTH * 0.6)
                    .child(
                        div()
                            .text_role(Role::Label, cx)
                                                        .text_color(subtle)
                            .child(eyebrow),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_role(Role::Page, cx)
                            .child(title),
                    ),
            )
            .when(listed, |d| {
                d.child(ui::search(&self.query))
                    .child(crate::add::button(cx.entity().downgrade(), cx))
            });
        let mut content = div().flex().flex_col().gap(space.s4);
        if listed {
            content = content.child(parts::muted(
                "Where the models come from, and the keys that unlock them",
                cx,
            ));
        }
        if let Some(error) = self.error.clone() {
            content = content.child(ui::inline_error(error, cx));
            if !self.models.read(|s| s.loaded) {
                content = content.child(
                    div().flex().child(
                        ui::button("load-again", "Try again", ui::ButtonKind::Secondary, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                    ),
                );
            }
        }
        for warning in self.models.read(|s| s.warnings.clone()) {
            content = content.child(parts::muted(warning, cx));
        }
        if self.loading {
            content = content.child(parts::muted("Reading your providers…", cx));
        } else if self.models.read(|s| s.loaded) {
            content = match opened {
                Some((provider, models)) => content.child(self.provider_page(provider, models, cx)),
                None => match image {
                    Some(_) => content.child(self.image_page()),
                    None => content.child(self.overview(window, cx)),
                },
            };
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(color.conversation)
            // The window puts this page in a rounded sheet, which does not clip its corners.
            .rounded(theme::get(cx).radius.lg)
            .text_color(color.text)
            .font_family(ui_font)
            .child(head)
            .children(self.look_only.clone().map(|why| ui::band(why, cx)))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(
                div()
                    .id("providers-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(space.s6)
                    .py(space.s4)
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        content
                            .flex_none()
                            .w_full()
                            .max_w(theme::COLUMN_WIDTH + theme::RAIL_MAX_WIDTH),
                    ),
                    )
                    .child(ui::scroll_bars("providers-bar", &self.scroll)),
            )
    }
}

#[cfg(test)]
impl ProvidersPage {
    pub(crate) fn error_shown(&self) -> Option<String> {
        self.error.clone()
    }

    pub(crate) fn connection_tab(&self) -> Option<Entity<ConnectionTab>> {
        self.connection.clone()
    }
}
