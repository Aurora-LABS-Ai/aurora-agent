//! A select (drop-down list), with a search box when it is long. The Kit's
//! behaviour in the theme's colours.
//!
//! ```ignore
//! let model = select_state([Choice::new("a", "A"), Choice::new("b", "B").meta("fast")],
//!                          "a", true, window, cx);
//! cx.subscribe(&model, |this, _, e: &SelectEvent<Choices>, cx| {
//!     if let SelectEvent::Confirm(Some(value)) = e { .. }
//! });
//! ui::select(&model).width(theme::MENU_WIDTH)
//! ```
//!
//! A list of models: `Choice::new(..).provider(who)` puts the provider's logo
//! before the name, in the list and in the closed box. A row without one in
//! such a list keeps the logo's place empty, so the names stand in one line.
//! Give a list that already exists new rows with [`Choice::replace`].

use crate::brand::{self, AvatarSize, Who};
use crate::{tool_mark, Name, ToolIconSet};
use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::component::select::{SearchableVec, Select, SelectItem};
use gpui_kit::component::IndexPath;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub use gpui_kit::component::select::{SelectEvent, SelectState};

/// One row of a select.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub value: SharedString,
    pub label: SharedString,
    /// Quiet words at the right of the row.
    pub meta: Option<SharedString>,
    provider: Option<Provider>,
    /// Some row of the same list has a logo.
    among_logos: bool,
    /// A drawing set the row shows a few marks of.
    samples: Option<ToolIconSet>,
}

/// The marks that stand for a set in a list: read, edit, search, command.
const SAMPLES: [Name; 4] = [Name::FileRead, Name::FileEdit, Name::Search, Name::Terminal];

/// Whose model a row is: what [`Who`] says, kept.
#[derive(Clone, Debug, PartialEq)]
struct Provider {
    id: SharedString,
    name: SharedString,
    nickname: SharedString,
    base_url: SharedString,
}

impl Provider {
    fn who(&self) -> Who<'_> {
        Who {
            id: &self.id,
            name: &self.name,
            nickname: &self.nickname,
            base_url: &self.base_url,
        }
    }
}

impl Choice {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            meta: None,
            provider: None,
            among_logos: false,
            samples: None,
        }
    }

    /// The row shows a few marks of this drawing set at its end.
    pub fn samples(mut self, set: ToolIconSet) -> Self {
        self.samples = Some(set);
        self
    }

    pub fn meta(mut self, meta: impl Into<SharedString>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    /// This row is a model of this provider: its logo stands before the name.
    pub fn provider(mut self, who: Who) -> Self {
        self.provider = Some(Provider {
            id: who.id.to_string().into(),
            name: who.name.to_string().into(),
            nickname: who.nickname.to_string().into(),
            base_url: who.base_url.to_string().into(),
        });
        self
    }

    /// Whose logo the row wears.
    pub fn whose(&self) -> Option<Who<'_>> {
        self.provider.as_ref().map(Provider::who)
    }

    /// New rows for a list that exists, which also sets how wide it opens.
    /// Choose the value again afterwards.
    pub fn replace(
        state: &Entity<SelectState<Choices>>,
        mut choices: Vec<Choice>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let listed = prepare(&mut choices);
        cx.default_global::<Words>().0.insert(state.entity_id(), listed);
        state.update(cx, |state, cx| {
            state.set_items(SearchableVec::new(choices), window, cx)
        });
    }
}

/// The logo's place before a name: the logo, or the same room left empty.
fn lead(choice: &Choice, part: &str, cx: &App) -> Div {
    let value = choice.value.clone();
    let mark = choice.whose().map(|who| brand::avatar(who, AvatarSize::Inline, cx));
    let kind = if mark.is_some() { "mark" } else { "blank" };
    let part = part.to_string();
    div()
        .debug_selector(move || format!("select-{part}{kind}-{value}"))
        .flex_none()
        .size(theme::icon::MD)
        .children(mark)
}

/// A model in the closed box: its logo and name.
#[derive(IntoElement)]
struct Chosen(Choice);

impl RenderOnce for Chosen {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let value = self.0.value.clone();
        div()
            .flex()
            .items_center()
            .gap(theme::get(cx).space.s2)
            .w_full()
            .min_w_0()
            .child(lead(&self.0, "chosen-", cx))
            .child(
                div()
                    .debug_selector(move || format!("select-chosen-name-{value}"))
                    .min_w_0()
                    .truncate()
                    .child(self.0.label.clone()),
            )
    }
}

impl SelectItem for Choice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &SharedString {
        &self.value
    }

    fn matches(&self, query: &str) -> bool {
        let query = query.to_lowercase();
        self.label.to_lowercase().contains(&query)
            || self
                .meta
                .as_ref()
                .is_some_and(|m| m.to_lowercase().contains(&query))
    }

    fn display_title(&self) -> Option<AnyElement> {
        // Only a model: every other closed box keeps the Kit's plain words.
        self.provider.is_some().then(|| Chosen(self.clone()).into_any_element())
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme::get(cx);
        let (gap, gap_logo, subtle) = (t.space.s3, t.space.s2, t.color.text_subtle);
        let logos = self.among_logos;
        let (of_name, of_meta) = (self.value.clone(), self.value.clone());
        let name = div()
            .debug_selector(move || format!("select-name-{of_name}"))
            .truncate()
            .child(self.label.clone());
        let meta = self.meta.clone().map(|meta| {
            div()
                .debug_selector(move || format!("select-meta-{of_meta}"))
                .truncate()
                .text_role(Role::Quiet, cx)
                .text_color(subtle)
                .child(meta)
                .map(|d| {
                    if logos {
                        // The provider's word stays whole: the name gives way.
                        d.flex_none().max_w(theme::MENU_WIDTH * 0.6)
                    } else {
                        d.min_w_0()
                    }
                })
        });
        div()
            .flex()
            .flex_1()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap(gap)
            .map(|d| {
                if logos {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(gap_logo)
                            .min_w_0()
                            .child(lead(self, "", cx))
                            .child(name.min_w_0()),
                    )
                } else {
                    // The name keeps its place; the quiet second word gives way.
                    d.child(name.flex_none().max_w_full())
                }
            })
            .children(meta)
            .children(self.samples.map(|set| {
                let value = self.value.clone();
                div()
                    .debug_selector(move || format!("select-samples-{value}"))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(gap_logo)
                    .children(
                        SAMPLES
                            .map(|name| tool_mark(name, cx).of(set).text_color(subtle)),
                    )
            }))
    }
}

pub type Choices = SearchableVec<Choice>;

/// The state a view keeps. `chosen` is a value; an unknown one selects nothing.
pub fn select_state(
    choices: impl IntoIterator<Item = Choice>,
    chosen: &str,
    searchable: bool,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SelectState<Choices>> {
    let mut choices: Vec<Choice> = choices.into_iter().collect();
    let listed = prepare(&mut choices);
    let at = choices
        .iter()
        .position(|c| c.value.as_ref() == chosen)
        .map(IndexPath::new);
    let state = cx.new(|cx| {
        SelectState::new(SearchableVec::new(choices), at, window, cx).searchable(searchable)
    });
    cx.default_global::<Words>().0.insert(state.entity_id(), listed);
    state
}

/// Tells each row whether its list shows logos, and gives the list's words.
fn prepare(choices: &mut [Choice]) -> Listed {
    let logos = choices.iter().any(|c| c.provider.is_some());
    for choice in choices.iter_mut() {
        choice.among_logos = logos;
    }
    let rows = choices
        .iter()
        .map(|c| (c.label.clone(), c.meta.clone()))
        .collect();
    let samples = choices.iter().any(|c| c.samples.is_some());
    Listed { rows, logos, samples }
}

/// The words of each list made here, to open it wide enough for them.
#[derive(Default)]
struct Words(std::collections::HashMap<EntityId, Listed>);

struct Listed {
    rows: Vec<(SharedString, Option<SharedString>)>,
    logos: bool,
    samples: bool,
}

impl Global for Words {}

/// How wide the list must be for its longest row.
fn widest(state: EntityId, window: &mut Window, cx: &App) -> Pixels {
    let t = theme::get(cx);
    let Some(listed) = cx.try_global::<Words>().and_then(|w| w.0.get(&state)) else {
        return t.space.s1;
    };
    let wide = |text: &SharedString, size: Pixels| {
        let mut face = window.text_style().font();
        face.family = t.ui_font.clone();
        let run = TextRun {
            len: text.len(),
            font: face,
            color: t.color.text,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window.text_system().shape_line(text.clone(), size, &[run], None).width
    };
    let mut most = t.space.s1;
    for (label, meta) in &listed.rows {
        let size = |role| t.roles.get(role).size;
        let meta = meta.as_ref().map_or(t.space.s1, |m| wide(m, size(Role::Quiet)) + t.space.s3);
        most = most.max(wide(label, size(Role::Name)) + meta);
    }
    if listed.logos {
        most += theme::icon::MD + t.space.s2;
    }
    if listed.samples {
        most += (theme::icon::LG + t.space.s2) * SAMPLES.len() as f32 + t.space.s3;
    }
    // The row's padding and the tick of the chosen one.
    most + t.space.s6 * 2.0
}

#[derive(IntoElement)]
pub struct Dropdown {
    state: Entity<SelectState<Choices>>,
    width: Option<Pixels>,
    placeholder: SharedString,
    disabled: bool,
}

pub fn select(state: &Entity<SelectState<Choices>>) -> Dropdown {
    Dropdown {
        state: state.clone(),
        width: None,
        placeholder: "Choose".into(),
        disabled: false,
    }
}

impl Dropdown {
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Dropdown {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme::get(cx);
        let color = t.color;
        // A keyboard mark only: a click must not brighten the edge.
        let focused = window.last_input_was_keyboard()
            && self.state.focus_handle(cx).contains_focused(window, cx);
        let closed = self.width.unwrap_or(theme::MENU_WIDTH);
        // The list is as wide as its longest row needs, within reason.
        let open = widest(self.state.entity_id(), window, cx)
            .max(closed)
            .min(theme::IMAGE_BOX_WIDTH);
        div()
            .id(("select-box", self.state.entity_id()))
            .flex()
            .items_center()
            .h(t.control.lg.height)
            .w(closed)
            .max_w_full()
            .rounded(t.control.md.radius)
            .border(theme::stroke::HAIRLINE)
            .border_color(if focused { color.focus } else { color.input_line })
            .bg(color.field)
            .text_role(Role::Name, cx)
            .text_color(color.text)
            .when(self.disabled, |d| {
                d.opacity(theme::opacity::DIM).cursor_not_allowed()
            })
            .when(!self.disabled, |d| {
                d.active(|s| s.bg(color.field.blend(color.press)))
            })
            .child(
                Select::new(&self.state)
                    .appearance(false)
                    .menu_width(open)
                    .disabled(self.disabled)
                    .placeholder(self.placeholder)
                    .search_placeholder("Search"),
            )
    }
}

#[cfg(test)]
mod tests {
    // By name: a glob would bring a `test` macro that recurses.
    use super::{select, select_state, Choice, Choices, SelectState};
    use crate::brand::Who;
    use aurora_theme::{self as theme, Role};
    use gpui_kit::component::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        div, px, size, AppContext as _, Bounds, Context, Entity, InteractiveElement as _,
        IntoElement, Modifiers, ParentElement as _, Pixels, Render, SharedString, Styled as _,
        TestAppContext, TextRun, VisualTestContext, Window,
    };

    const LONG: &str = "Qwen 3 Coder Next 480B Instruct Thinking Preview FP8 with a very long tail \
                        of words that no list could ever hold in one line, however wide it opens";

    struct Page(Entity<SelectState<Choices>>);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().p(px(40.)).child( // theme-exempt: test window
                div()
                    .debug_selector(|| "box".into())
                    .w(theme::MENU_WIDTH)
                    .child(select(&self.0)),
            )
        }
    }

    fn acme() -> Who<'static> {
        Who { id: "acme", name: "Acme", ..Who::default() }
    }

    fn default_row() -> Choice {
        Choice::new("", "Same as chat model").meta("default")
    }

    fn model(value: &str, label: &str) -> Choice {
        Choice::new(value.to_string(), label.to_string())
            .meta("Antigravity")
            .provider(acme())
    }

    fn open<'a>(
        cx: &'a mut TestAppContext,
        choices: Vec<Choice>,
        chosen: &'static str,
    ) -> (Entity<SelectState<Choices>>, &'a mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(cx, theme::Appearance::Dark);
        });
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let state = select_state(choices, chosen, false, window, cx);
            made = Some(state.clone());
            let page = cx.new(|_| Page(state));
            Root::new(page, window, cx)
        });
        cx.simulate_resize(size(px(1000.), px(700.))); // theme-exempt: test window
        frames(cx);
        (made.expect("a list"), cx)
    }

    fn frames(cx: &mut VisualTestContext) {
        for _ in 0..4 {
            cx.update(|window, cx| window.render_frame(cx));
            cx.run_until_parked();
        }
    }

    fn click_box(cx: &mut VisualTestContext) {
        let at = cx.debug_bounds("box").expect("the box").center();
        cx.simulate_click(at, Modifiers::default());
        frames(cx);
    }

    fn found(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
        cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}"))
    }

    /// How wide these words are when nothing cuts them.
    fn whole(cx: &mut VisualTestContext, words: &'static str, role: Role) -> Pixels {
        cx.update(|window, cx| {
            let t = theme::get(cx);
            let mut font = window.text_style().font();
            font.family = t.ui_font.clone();
            let run = TextRun {
                len: words.len(),
                font,
                color: t.color.text,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let size = t.roles.get(role).size;
            window
                .text_system()
                .shape_line(SharedString::from(words), size, &[run], None)
                .width
        })
    }

    #[gpui_kit::test]
    fn the_closed_box_wears_the_chosen_models_logo(cx: &mut TestAppContext) {
        let (_, cx) = open(cx, vec![default_row(), model("a:one", "Swift 1")], "a:one");
        let inside = found(cx, "box");
        let mark = found(cx, "select-chosen-mark-a:one");
        let name = found(cx, "select-chosen-name-a:one");
        assert_eq!(mark.size.width, theme::icon::MD);
        assert!(mark.left() >= inside.left() && mark.right() < name.left(), "{mark:?} {name:?}");
        assert!(name.right() <= inside.right());
    }

    #[gpui_kit::test]
    fn a_row_that_is_no_model_has_no_logo_in_the_closed_box(cx: &mut TestAppContext) {
        let (_, cx) = open(cx, vec![default_row(), model("a:one", "Swift 1")], "");
        assert!(cx.debug_bounds("select-chosen-mark-").is_none());
        assert!(cx.debug_bounds("select-chosen-blank-").is_none());
    }

    #[gpui_kit::test]
    fn in_the_list_every_name_starts_on_one_line(cx: &mut TestAppContext) {
        let (_, cx) = open(cx, vec![default_row(), model("a:one", "Swift 1")], "a:one");
        click_box(cx);
        assert_eq!(found(cx, "select-mark-a:one").size.width, theme::icon::MD);
        assert!(cx.debug_bounds("select-mark-").is_none(), "no logo on the default row");
        assert!(cx.debug_bounds("select-blank-").is_some());
        assert_eq!(found(cx, "select-name-").left(), found(cx, "select-name-a:one").left());
    }

    #[gpui_kit::test]
    fn a_list_without_models_keeps_no_place_for_a_logo(cx: &mut TestAppContext) {
        let plain = vec![Choice::new("", "Auto"), Choice::new("b", "English")];
        let (_, cx) = open(cx, plain, "b");
        assert!(cx.debug_bounds("select-chosen-blank-b").is_none());
        click_box(cx);
        assert!(cx.debug_bounds("select-name-b").is_some(), "the list opened");
        assert!(cx.debug_bounds("select-blank-b").is_none());
    }

    #[gpui_kit::test]
    fn a_long_name_gives_way_and_the_logo_and_provider_stay(cx: &mut TestAppContext) {
        let (_, cx) = open(cx, vec![default_row(), model("a:long", LONG)], "a:long");
        let inside = found(cx, "box");
        let mark = found(cx, "select-chosen-mark-a:long");
        assert_eq!(mark.size.width, theme::icon::MD);
        assert!(mark.left() >= inside.left());
        assert!(found(cx, "select-chosen-name-a:long").right() <= inside.right());
        click_box(cx);
        let meta = found(cx, "select-meta-a:long");
        let provider = whole(cx, "Antigravity", Role::Quiet);
        assert!(meta.size.width >= provider, "cut: {:?} of {provider:?}", meta.size.width);
        let mark = found(cx, "select-mark-a:long");
        assert_eq!(mark.size.width, theme::icon::MD);
        assert!(mark.right() < found(cx, "select-name-a:long").left());
    }

    #[gpui_kit::test]
    fn rows_that_arrive_later_open_the_list_wide_enough(cx: &mut TestAppContext) {
        const NAME: &str = "Claude Opus 4.6 Thinking Preview (long context)";
        let (state, cx) = open(cx, vec![default_row()], "");
        cx.update(|window, cx| {
            let rows = vec![default_row(), model("a:later", NAME)];
            Choice::replace(&state, rows, window, cx);
        });
        frames(cx);
        click_box(cx);
        let name = found(cx, "select-name-a:later");
        let meta = found(cx, "select-meta-a:later");
        let (of_name, of_meta) = (
            whole(cx, NAME, Role::Name),
            whole(cx, "Antigravity", Role::Quiet),
        );
        assert!(name.size.width >= of_name, "cut: {:?} of {of_name:?}", name.size.width);
        assert!(meta.size.width >= of_meta, "cut: {:?} of {of_meta:?}", meta.size.width);
    }
}
