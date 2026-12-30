//! The marks on tool rows, in the drawing set the person picked (today's
//! `components/tools/tool-icons/`). Classic is Aurora's own icons. A set says
//! how some of them are drawn instead; what it leaves out stays Classic, and an
//! MCP tool's mark is never redrawn.
//!
//! ```ignore
//! ui::tool_mark(ui::Name::FileRead, cx).size(theme::icon::LG).text_color(t.color.text_muted)
//! ```
//!
//! The drawings are in `assets/tool-icons/`, converted shape for shape from the
//! web set. They have faces at different strengths, so they are drawn as
//! pictures in the wanted colour and not as one-colour icon masks.

mod art;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use aurora_theme as theme;
use gpui_kit::*;

use crate::{icon, Name};

/// A drawing set for tool rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToolIconSet {
    #[default]
    Classic,
    Isometric,
    Vernier,
}

impl ToolIconSet {
    /// The list's order.
    pub const ALL: [ToolIconSet; 3] = [Self::Classic, Self::Isometric, Self::Vernier];

    /// The set saved under this id; one this build does not know is Classic.
    pub fn from_id(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|set| set.id() == id)
            .unwrap_or_default()
    }

    /// What is saved.
    pub fn id(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Isometric => "isometric",
            Self::Vernier => "vernier",
        }
    }

    /// What is shown.
    pub fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Isometric => "Isometric",
            Self::Vernier => "Vernier",
        }
    }

    /// This set's own drawing of a mark, or `None` for the Classic one.
    fn drawing(self, name: Name) -> Option<&'static str> {
        // A set draws one mark for a command, whichever shell runs it.
        let name = match name {
            Name::ShellPosix | Name::ShellPwsh | Name::ShellCmd => Name::Terminal,
            other => other,
        };
        let marks = match self {
            Self::Classic => return None,
            Self::Isometric => art::ISOMETRIC,
            Self::Vernier => art::VERNIER,
        };
        marks.iter().find(|(mark, _)| *mark == name).map(|(_, svg)| *svg)
    }
}

#[derive(Default)]
struct Chosen(ToolIconSet);

impl Global for Chosen {}

/// The set tool rows are drawn in.
pub fn tool_icons(cx: &App) -> ToolIconSet {
    cx.try_global::<Chosen>().map_or_else(ToolIconSet::default, |c| c.0)
}

/// Picks the set by its saved id, and redraws the windows.
pub fn set_tool_icons(id: &str, cx: &mut App) {
    let set = ToolIconSet::from_id(id);
    if tool_icons(cx) != set {
        cx.set_global(Chosen(set));
        cx.refresh_windows();
    }
}

/// A tool row's mark. Like [`icon`] it takes a size and a colour, and without a
/// colour it draws in the text's.
#[derive(IntoElement)]
pub struct ToolMark {
    name: Name,
    set: Option<ToolIconSet>,
    size: Pixels,
    color: Option<Hsla>,
}

/// The mark in the set the person picked.
pub fn tool_mark(name: Name, _: &App) -> ToolMark {
    ToolMark {
        name,
        set: None,
        size: theme::icon::LG,
        color: None,
    }
}

impl ToolMark {
    /// Drawn in this set, whatever is picked: a preview of it.
    pub fn of(mut self, set: ToolIconSet) -> Self {
        self.set = Some(set);
        self
    }

    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }

    pub fn text_color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for ToolMark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let set = self.set.unwrap_or_else(|| tool_icons(cx));
        let color = self.color.unwrap_or_else(|| window.text_style().color);
        match set.drawing(self.name) {
            None => icon(self.name)
                .size(self.size)
                .text_color(color)
                .into_any_element(),
            Some(svg) => img(picture(svg, color, self.size * window.scale_factor()))
                .size(self.size)
                .flex_none()
                .into_any_element(),
        }
    }
}

type Drawn = (usize, String, u32);

thread_local! {
    static PICTURES: RefCell<HashMap<Drawn, Arc<Image>>> = RefCell::default();
}

/// The drawing in one colour, `side` screen pixels wide. GPUI rasterises a
/// picture at twice its written size, so it comes down smoothly.
fn picture(svg: &'static str, color: Hsla, side: Pixels) -> Arc<Image> {
    let c: Rgba = color.into();
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let ink = format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        byte(c.r),
        byte(c.g),
        byte(c.b),
        byte(c.a)
    );
    let side = f32::from(side).round().max(1.0) as u32;
    PICTURES.with_borrow_mut(|pictures| {
        pictures
            .entry((svg.as_ptr() as usize, ink.clone(), side))
            .or_insert_with(|| {
                let sized = svg.replacen(
                    r#"width="24" height="24""#,
                    &format!(r#"width="{side}" height="{side}""#),
                    1,
                );
                let inked = sized.replace("currentColor", &ink);
                Arc::new(Image::from_bytes(ImageFormat::Svg, inked.into_bytes()))
            })
            .clone()
    })
}
