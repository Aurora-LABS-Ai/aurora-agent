//! A page as data: blocks of rows, each row with the words it is found by. The
//! page frame draws them, and the search draws only the ones that match.

use aurora_ui as ui;
use gpui_kit::*;

use crate::search::covers;

// The tests read what a row says; the page only draws it.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct Line {
    /// The row's name.
    pub label: SharedString,
    /// The line under its name.
    pub hint: Option<SharedString>,
    words: String,
    /// Why the row's last change was not kept, as drawn under it.
    pub problem: Option<String>,
    /// Why it cannot be changed now, as drawn under its name.
    pub locked: Option<String>,
    row: AnyElement,
}

/// What a row is: its name, its hint, its control, and what is wrong with it.
pub(crate) struct Setting {
    label: SharedString,
    hint: Option<SharedString>,
    words: String,
    control: Option<AnyElement>,
    below: Vec<AnyElement>,
    problem: Option<String>,
    locked: Option<String>,
    nested: bool,
    stacked: bool,
}

pub(crate) fn setting(label: impl Into<SharedString>) -> Setting {
    Setting {
        label: label.into(),
        hint: None,
        words: String::new(),
        control: None,
        below: Vec::new(),
        problem: None,
        locked: None,
        nested: false,
        stacked: false,
    }
}

impl Setting {
    /// One short line, only for what the name does not say: what it costs, what
    /// it needs, what off means. `tests/words.rs` holds it to its length.
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Other names a person might search for.
    pub fn words(mut self, words: &str) -> Self {
        self.words.push(' ');
        self.words.push_str(words);
        self
    }

    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }

    pub fn below(mut self, below: impl IntoElement) -> Self {
        self.below.push(below.into_any_element());
        self
    }

    /// A failure to show under the row.
    pub fn problem(mut self, problem: Option<String>) -> Self {
        self.problem = self.problem.or(problem);
        self
    }

    /// Say why the row cannot be changed. The control must be disabled too.
    pub fn locked(mut self, reason: Option<impl Into<String>>) -> Self {
        self.locked = self.locked.or(reason.map(Into::into));
        self
    }

    pub fn nested(mut self) -> Self {
        self.nested = true;
        self
    }

    pub fn stacked(mut self) -> Self {
        self.stacked = true;
        self
    }

    fn into_line(self, cx: &App) -> Line {
        let words = format!(
            "{} {} {}",
            self.label,
            self.hint.as_deref().unwrap_or_default(),
            self.words
        );
        let mut row = ui::row(self.label.clone()).nested(self.nested);
        if let Some(hint) = self.hint.clone() {
            row = row.hint(hint);
        }
        let mut below = self.below;
        // A control under the words goes where it has the row's width to give
        // way in: beside the words it is as wide as it likes, and was cut off
        // in a narrow window.
        match self.control {
            Some(control) if self.stacked => below.insert(0, control),
            Some(control) => row = row.control(control),
            None => {}
        }
        if let Some(reason) = &self.locked {
            row = row.disabled(reason.clone());
        }
        if let Some(problem) = &self.problem {
            below.push(ui::inline_error(problem.clone(), cx).into_any_element());
        }
        if !below.is_empty() {
            let gap = aurora_theme::get(cx).space.s2;
            row = row.below(div().flex().flex_col().gap(gap).children(below));
        }
        Line {
            label: self.label,
            hint: self.hint,
            words,
            problem: self.problem,
            locked: self.locked,
            row: row.into_any_element(),
        }
    }
}

pub(crate) struct Block {
    pub title: SharedString,
    pub description: Option<SharedString>,
    /// The tab of its page this block is on, when the page has tabs.
    pub tab: &'static str,
    pub lines: Vec<Line>,
}

impl Block {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            description: None,
            tab: "",
            lines: Vec::new(),
        }
    }

    /// For the few blocks whose name says too little; most have none. As short
    /// as a hint.
    pub fn description(mut self, text: impl Into<SharedString>) -> Self {
        self.description = Some(text.into());
        self
    }

    pub fn tab(mut self, tab: &'static str) -> Self {
        self.tab = tab;
        self
    }

    pub fn row(mut self, row: Setting, cx: &App) -> Self {
        self.lines.push(row.into_line(cx));
        self
    }

    /// A row findable by `words`, drawn by the caller.
    pub fn line(mut self, words: impl Into<String>, row: impl IntoElement) -> Self {
        let words = words.into();
        self.lines.push(Line {
            label: words.clone().into(),
            hint: None,
            words,
            problem: None,
            locked: None,
            row: row.into_any_element(),
        });
        self
    }

    /// The rows that answer `query` on a page called `page`: all of them when
    /// the block's own header is the answer. `None` when nothing does.
    pub fn filtered(mut self, page: &str, query: &str) -> Option<Self> {
        let header = format!(
            "{} {}",
            self.title,
            self.description.as_deref().unwrap_or_default()
        );
        if !covers(&header, page, query) {
            let ancestry = format!("{header} {page}");
            self.lines.retain(|l| covers(&l.words, &ancestry, query));
        }
        (!self.lines.is_empty()).then_some(self)
    }

    /// Every word this block can be found by.
    pub fn words(&self) -> String {
        let mut words = format!(
            "{} {}",
            self.title,
            self.description.as_deref().unwrap_or_default()
        );
        for line in &self.lines {
            words.push(' ');
            words.push_str(&line.words);
        }
        words
    }

    pub fn into_section(self) -> ui::Section {
        let mut section = ui::section(self.title);
        if let Some(description) = self.description {
            section = section.description(description);
        }
        section.rows(self.lines.into_iter().map(|l| l.row))
    }
}
