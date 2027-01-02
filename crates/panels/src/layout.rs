//! Only navigation metadata survives a switch. A route never carries its document.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Surface {
    Build,
    Chat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    New,
    Files,
    Terminal,
    Canvas,
    Review,
    Agents,
    Phone,
    Memory,
    Browser,
    File,
    Project,
    Session,
    Agent,
    Artifact,
    Chat,
}

impl Kind {
    pub(crate) fn choices(surface: Surface) -> &'static [Kind] {
        use Kind::*;
        match surface {
            Surface::Build => &[Files, Terminal, Browser, Canvas, Review, Agents, Phone],
            Surface::Chat => &[Canvas, Memory],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::New => "New tab",
            Self::Files => "Files",
            Self::Terminal => "Terminal",
            Self::Canvas => "Canvas",
            Self::Review => "Review",
            Self::Agents => "Agents",
            Self::Phone => "Phone",
            Self::Memory => "Memory",
            Self::Browser => "Browser",
            Self::File => "File",
            Self::Project => "Project",
            Self::Session => "Conversation details",
            Self::Agent => "Agent",
            Self::Artifact => "Artifact",
            Self::Chat => "Chat",
        }
    }

    fn keyed(self) -> bool {
        matches!(
            self,
            Self::File | Self::Project | Self::Session | Self::Agent | Self::Artifact | Self::Chat
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tab {
    pub kind: Kind,
    pub title: String,
    /// Path, thread, artifact, child id, or user browser label. Empty for singletons.
    pub key: String,
    pub parent: Option<String>,
    pub surface: Option<Surface>,
    /// What a browser tab the person opened was showing, to open it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl Tab {
    pub fn panel(kind: Kind) -> Self {
        Self {
            kind,
            title: kind.label().into(),
            key: String::new(),
            parent: None,
            surface: None,
            url: None,
        }
    }

    pub fn visible(&self, surface: Surface) -> bool {
        match self.kind {
            Kind::Chat => self.surface == Some(surface),
            // Memory stays beside a project chat too, as today's dock keeps it.
            Kind::New | Kind::Artifact | Kind::Memory | Kind::Canvas => true,
            _ => surface == Surface::Build,
        }
    }

    fn valid(&self) -> bool {
        (!self.kind.keyed() || !self.key.is_empty())
            && (self.kind.keyed() || self.kind == Kind::Browser || self.key.is_empty())
            && (self.kind != Kind::Chat || self.surface.is_some())
            && (self.kind != Kind::Agent || self.parent.is_some())
    }
}

pub type Id = usize;

#[derive(Serialize, Deserialize)]
pub struct Snapshot {
    tabs: Vec<Tab>,
    active: Option<usize>,
    width: f32,
    /// Terminal text size, in steps from the theme's code size.
    #[serde(default)]
    pub(crate) terminal_zoom: i16,
}

pub(crate) struct Layout {
    pub entries: Vec<(Id, Tab)>,
    next: Id,
    selected: Option<Id>,
    pub open: bool,
    pub expanded: bool,
    pub surface: Surface,
    pub width: f32,
}

impl Layout {
    pub fn new(surface: Surface) -> Self {
        Self {
            entries: vec![],
            next: 0,
            selected: None,
            open: false,
            expanded: false,
            surface,
            width: aurora_theme::DOCK_SHARE,
        }
    }

    pub fn visible(&self) -> impl DoubleEndedIterator<Item = &(Id, Tab)> {
        self.entries
            .iter()
            .filter(|(_, tab)| tab.visible(self.surface))
    }

    pub fn active(&self) -> Option<Id> {
        if !self.open {
            return None;
        }
        self.visible()
            .find(|(id, _)| Some(*id) == self.selected)
            .or_else(|| self.visible().next())
            .map(|(id, _)| *id)
    }

    pub fn show(&mut self) {
        self.open = true;
        if self.active().is_none() {
            self.insert(Tab::panel(Kind::New), None);
        }
    }

    pub fn hide(&mut self) {
        self.open = false;
        self.expanded = false;
    }

    pub fn select(&mut self, id: Id) {
        if self.visible().any(|(i, _)| *i == id) {
            self.selected = Some(id);
            self.open = true;
        }
    }

    /// A launch from New tab consumes it, including when focusing an existing singleton.
    pub fn insert(&mut self, tab: Tab, replace: Option<Id>) -> bool {
        if !tab.valid() || !tab.visible(self.surface) {
            return false;
        }
        let slot = replace.and_then(|old| {
            self.entries
                .iter()
                .position(|(id, t)| *id == old && t.kind == Kind::New)
        });
        if replace.is_some() && slot.is_none() {
            return false;
        }
        let existing = self
            .entries
            .iter()
            .position(|(_, t)| tab.kind != Kind::New && t.kind == tab.kind && t.key == tab.key);
        let id = if let Some(pos) = existing {
            // A browser tab already open keeps its page's name and address.
            if tab.kind != Kind::Browser {
                self.entries[pos].1 = tab;
            }
            let id = self.entries[pos].0;
            if let Some(slot) = slot {
                self.entries.remove(slot);
            }
            id
        } else {
            self.next += 1;
            let entry = (self.next, tab);
            if let Some(slot) = slot {
                self.entries[slot] = entry;
            } else {
                self.entries.push(entry);
            }
            self.next
        };
        self.selected = Some(id);
        self.open = true;
        true
    }

    /// The key of another browser page: the one with no key is the chat's own,
    /// which its agent drives, and the person's are `user-1`, `user-2`, …
    pub fn page_key(&self) -> String {
        let pages = self.entries.iter().filter(|(_, t)| t.kind == Kind::Browser);
        if !pages.clone().any(|(_, t)| t.key.is_empty()) {
            return String::new();
        }
        let last = pages
            .filter_map(|(_, t)| t.key.strip_prefix("user-")?.parse::<u32>().ok())
            .max()
            .unwrap_or(0);
        format!("user-{}", last + 1)
    }

    pub fn close(&mut self, id: Id) {
        let Some(pos) = self.entries.iter().position(|(i, _)| *i == id) else {
            return;
        };
        let current = self.active();
        self.entries.remove(pos);
        if current == Some(id) || self.selected == Some(id) {
            self.selected = self.entries[pos..]
                .iter()
                .chain(self.entries[..pos].iter().rev())
                .find(|(_, t)| t.visible(self.surface))
                .map(|(i, _)| *i);
        }
        if self.visible().next().is_none() {
            self.hide();
        }
        if self.entries.is_empty() {
            self.entries = Vec::new();
        }
    }

    pub fn move_to(&mut self, from: Id, to: Id) {
        let index = |id| {
            self.entries
                .iter()
                .position(|(i, t)| *i == id && t.visible(self.surface))
        };
        if let (Some(a), Some(b)) = (index(from), index(to)) {
            let entry = self.entries.remove(a);
            self.entries.insert(b, entry);
        }
    }

    pub fn navigate(&mut self, key: &str, reorder: bool) -> bool {
        let Some(current) = self.active() else {
            return false;
        };
        let ids: Vec<_> = self.visible().map(|(i, _)| *i).collect();
        let Some(at) = ids.iter().position(|i| *i == current) else {
            return false;
        };
        let dest = match key {
            "left" => (at + ids.len() - 1) % ids.len(),
            "right" => (at + 1) % ids.len(),
            "home" => 0,
            "end" => ids.len() - 1,
            _ => return false,
        };
        if reorder {
            self.move_to(current, ids[dest]);
        } else {
            self.select(ids[dest]);
        }
        true
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut snapshot = Snapshot {
            tabs: vec![],
            active: None,
            width: self.width,
            terminal_zoom: 0,
        };
        for (id, tab) in &self.entries {
            if tab.kind == Kind::File {
                continue;
            }
            if self.selected == Some(*id) {
                snapshot.active = Some(snapshot.tabs.len());
            }
            snapshot.tabs.push(tab.clone());
        }
        snapshot
    }

    pub fn restore(&mut self, snapshot: Snapshot, available: impl Fn(Kind) -> bool) {
        self.entries = Vec::new();
        self.selected = None;
        let surface = self.surface;
        let mut selected = None;
        for (i, tab) in snapshot.tabs.into_iter().enumerate() {
            if tab.kind == Kind::File || !available(tab.kind) {
                continue;
            }
            self.surface = if tab.kind == Kind::Chat {
                tab.surface.unwrap_or(Surface::Build)
            } else {
                Surface::Build
            };
            if self.insert(tab, None) && Some(i) == snapshot.active {
                selected = self.selected;
            }
        }
        self.selected = selected.or_else(|| self.entries.first().map(|e| e.0));
        self.surface = surface;
        self.width = if snapshot.width > 0. && snapshot.width < 1. {
            snapshot.width
        } else {
            aurora_theme::DOCK_SHARE
        };
        self.hide();
    }
}

/// Exactly one owner of the live body. Drop it *before* constructing a successor,
/// so even switching between large documents needs no overlap of their buffers.
pub(crate) struct Mount<T>(Option<(Id, T)>);

impl<T> Mount<T> {
    pub fn empty() -> Self {
        Self(None)
    }
    pub fn current(&self) -> Option<&T> {
        self.0.as_ref().map(|(_, body)| body)
    }
    /// Whether the body of the tab `id` is the one held.
    pub fn holds(&self, id: Id) -> bool {
        self.0.as_ref().is_some_and(|(held, _)| *held == id)
    }
    pub fn sync(&mut self, id: Option<Id>, create: impl FnOnce(Id) -> T) {
        if self.0.as_ref().map(|m| m.0) == id {
            return;
        }
        self.0 = None;
        self.0 = id.map(|i| (i, create(i)));
    }
}
