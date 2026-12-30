//! Text roles: the ONE table of fonts, sizes, weights and line heights
//! (`DOCS/native-window/type.md`). A package says WHAT a text is:
//! `div().text_role(Role::Help, cx)`. Change a row here and the whole window
//! follows.

use gpui_kit::{px, App, FontWeight, Pixels, SharedString, Styled};

use crate::{get, Settings, CHAT_LINE_LIMITS, HEADING_FONT, SYSTEM_UI_FONT, UI_FONT};

/// What a text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The name of the one thing a page is about: a skill, a server.
    Title,
    /// What that thing is, said under its name and above the text.
    Lead,
    /// A page's title.
    Page,
    /// The title of a large panel, or a dialog's.
    Section,
    /// A settings group's title.
    Group,
    /// The app's or page's name in a side bar.
    AppName,
    /// A setting, a row, a menu entry, a field's text, a closed picker.
    Name,
    /// A button, a tab, the chosen row, the name in a card.
    Strong,
    /// Sentences that explain; empty and error messages.
    Help,
    /// A count, time, badge, key, file size, the second word of a row.
    Quiet,
    /// A group label above a list.
    Label,
    /// A tool row in a chat.
    Tool,
    /// A thought.
    Thought,
    /// The agent's reply.
    Reply,
    ReplyHead1,
    ReplyHead2,
    ReplyHead3,
    ReplyHead4,
    /// The person's own message, and the message box.
    Own,
    /// A table in a reply.
    Table,
    /// Tool output and code cards.
    Code,
    /// Code inside a line of a reply.
    CodeInline,
}

const ROLES: usize = Role::CodeInline as usize + 1;

/// Everything about how one role is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct TextSpec {
    pub font: SharedString,
    pub size: Pixels,
    pub weight: FontWeight,
    /// Line height as a multiple of the size.
    pub line: f32,
}

/// The table, built for the saved settings.
#[derive(Clone, Debug)]
pub struct TextTable([TextSpec; ROLES]);

impl TextTable {
    pub fn get(&self, role: Role) -> &TextSpec {
        &self.0[role as usize]
    }

    /// Change one role, for tests of who follows it.
    pub fn set(&mut self, role: Role, spec: TextSpec) {
        self.0[role as usize] = spec;
    }

    pub(crate) fn new(s: &Settings) -> Self {
        let ui: SharedString = s.ui_font.clone().into();
        let heading: SharedString = if s.ui_font == UI_FONT {
            HEADING_FONT.into()
        } else if s.ui_font == SYSTEM_UI_FONT {
            SYSTEM_UI_FONT.into()
        } else {
            ui.clone()
        };
        let code: SharedString = s.code_font.clone().into();
        // Chrome follows the interface size, the chat the chat size.
        let chrome = s.ui_size / 14.0;
        let chat = s.chat_size / 15.0;
        let spec = |font: &SharedString, size: f32, weight: f32, line: f32| TextSpec {
            font: font.clone(),
            size: px(size),
            weight: FontWeight(weight),
            line,
        };
        let c = |font: &SharedString, size: f32, weight: f32, line: f32| spec(font, size * chrome, weight, line);
        let r = |font: &SharedString, size: f32, weight: f32, line: f32| spec(font, size * chat, weight, line);
        let own_line = (s.chat_line - 0.125).max(CHAT_LINE_LIMITS.0);
        let code_size = s.code_size - 1.0;
        // In the order of `Role`.
        Self([
            c(&heading, 28.0, 600.0, 1.25),
            c(&ui, 17.0, 400.0, 1.5),
            c(&heading, 24.0, 600.0, 1.3),
            c(&heading, 18.0, 600.0, 1.3),
            c(&heading, 16.0, 500.0, 1.4),
            c(&heading, 15.0, 600.0, 1.4),
            c(&ui, 14.0, 400.0, 1.4),
            c(&ui, 14.0, 500.0, 1.4),
            c(&ui, 14.0, 400.0, 1.45),
            c(&ui, 12.0, 400.0, 1.4),
            // As large as `Quiet`: nothing in the window is smaller than 12.
            c(&ui, 12.0, 500.0, 1.4),
            c(&ui, 12.0, 400.0, 1.4),
            // In the code face, as in today's window.
            c(&code, 13.0, 400.0, 1.55),
            r(&ui, 15.0, 400.0, s.chat_line),
            r(&heading, 18.0, 600.0, 1.3),
            r(&heading, 16.5, 600.0, 1.3),
            r(&heading, 15.0, 600.0, 1.3),
            r(&heading, 15.0, 600.0, 1.3),
            r(&ui, 15.0, 400.0, own_line),
            r(&ui, 14.0, 400.0, 1.45),
            spec(&code, code_size, 400.0, 1.5),
            // 13.5 in text of 15, and in a table of 14: a code face is wider
            // than the text's, so at the same size it looks larger.
            r(&code, 13.5, 400.0, s.chat_line),
        ])
    }
}

/// `div().text_role(Role::Name, cx)`: font, size, weight and line height.
pub trait TextRole: Styled + Sized {
    fn text_role(self, role: Role, cx: &App) -> Self {
        let spec = get(cx).roles.get(role);
        self.font_family(spec.font.clone())
            .text_size(spec.size)
            .font_weight(spec.weight)
            .line_height(gpui_kit::relative(spec.line))
    }
}

impl<T: Styled> TextRole for T {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_name_role_updates_the_single_table_entry() {
        let mut table = TextTable::new(&Settings::default());
        assert_eq!(table.get(Role::Name).size, px(14.0));
        let mut big = table.get(Role::Name).clone();
        big.size = px(30.0);
        table.set(Role::Name, big);
        assert_eq!(table.get(Role::Name).size, px(30.0));
        // Name, what it is, the text: each a clear step under the one above.
        let size = |role| table.get(role).size;
        assert!(size(Role::Title) > size(Role::Page) && size(Role::Page) > size(Role::Lead));
        assert!(size(Role::Lead) > size(Role::Reply));
        // Other roles stay on their own rows; nothing smaller than 12.
        assert!(table.get(Role::Label).size >= px(12.0));
        assert!(table.get(Role::Quiet).size >= px(12.0));
    }

    #[test]
    fn ui_size_scales_chrome_roles_without_changing_chat_roles() {
        let base = TextTable::new(&Settings::default());
        let mut wide = Settings::default();
        wide.ui_size = 28.0;
        let scaled = TextTable::new(&wide);
        assert_eq!(scaled.get(Role::Name).size, base.get(Role::Name).size * 2.0);
        assert_eq!(scaled.get(Role::Page).size, base.get(Role::Page).size * 2.0);
        assert_eq!(scaled.get(Role::Reply).size, base.get(Role::Reply).size);
    }
}
