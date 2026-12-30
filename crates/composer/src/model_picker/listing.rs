//! What the picker's list shows in each of its views (pure). The same rules
//! as today's `ModelSelector.tsx`.

use aurora_models::picker::{self, PickerModel};
use aurora_models::State;

/// As many most used models as join the picked one in the star list.
const MOST_USED: usize = 5;
/// The providers whose logos the footer offers.
pub const FOOT_PROVIDERS: usize = 5;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum View {
    /// The star list.
    #[default]
    Frequent,
    /// One row for every provider.
    All,
    /// One provider's models; `from_all`: where the way back leads.
    Provider { id: String, from_all: bool },
}

#[derive(Clone, Debug)]
pub struct Door {
    pub id: String,
    pub name: String,
    pub count: usize,
}

#[derive(Clone, Debug)]
pub enum Line {
    /// The provider whose page is open, with the way back. Not a row.
    PageHead(Door),
    /// A provider's name over its search results. Not a row.
    Heading(Door),
    Model { row: PickerModel, show_provider: bool, detail: bool },
    /// Opens that provider's page.
    Provider(Door),
}

impl Line {
    /// Whether the arrows stop on it.
    pub fn is_row(&self) -> bool {
        matches!(self, Line::Model { .. } | Line::Provider(_))
    }
}

pub struct Listing {
    pub lines: Vec<Line>,
    /// The view actually drawn: an empty star list, or a page whose provider
    /// is gone, shows all providers.
    pub view: View,
    pub foot: Vec<Door>,
    /// Models in this tab.
    pub total: usize,
    pub has_frequent: bool,
}

pub struct Ask<'a> {
    pub view: &'a View,
    pub query: &'a str,
    pub current: &'a str,
    /// Aurora Chat, and whether its picture tab is open.
    pub chat: bool,
    pub pictures: bool,
    pub now: i64,
}

fn door(group: &picker::Group) -> Door {
    Door { id: group.provider_id.clone(), name: group.provider_name.clone(), count: group.models.len() }
}

pub fn listing(state: &State, ask: &Ask) -> Listing {
    let mut tab = state.picker_models(ask.chat);
    tab.retain(|row| row.image == ask.pictures);
    let total = tab.len();

    let find = |key: &str| tab.iter().find(|r| r.selection() == key).cloned();
    let frequent: Vec<PickerModel> = find(ask.current)
        .into_iter()
        .chain(state.most_used(&tab, ask.current, ask.now, MOST_USED).iter().filter_map(|k| find(k)))
        .collect();

    let all_groups = picker::groups(tab.clone(), &state.providers);
    let mut foot: Vec<String> = Vec::new();
    for id in frequent.iter().map(|r| &r.provider_id).chain(all_groups.iter().map(|g| &g.provider_id)) {
        if !foot.contains(id) {
            foot.push(id.clone());
        }
    }
    let foot = foot
        .iter()
        .take(FOOT_PROVIDERS)
        .filter_map(|id| all_groups.iter().find(|g| g.provider_id == *id).map(door))
        .collect();
    let has_frequent = !frequent.is_empty();

    let query = ask.query.trim();
    let view = match ask.view {
        View::Frequent if !has_frequent => View::All,
        View::Provider { id, .. } if !all_groups.iter().any(|g| g.provider_id == *id) => View::All,
        view => view.clone(),
    };
    let model = |row: PickerModel, show_provider: bool| {
        let detail = !show_provider && !row.image;
        Line::Model { row, show_provider, detail }
    };
    let mut lines = Vec::new();
    if !query.is_empty() {
        // A search owns the list: every match under its provider's name.
        let found = tab.iter().filter(|r| picker::matches(r, query)).cloned().collect();
        for group in picker::groups(found, &state.providers) {
            lines.push(Line::Heading(door(&group)));
            lines.extend(group.models.into_iter().map(|row| model(row, false)));
        }
    } else {
        match &view {
            View::Frequent => lines.extend(frequent.into_iter().map(|row| model(row, true))),
            View::All => lines.extend(all_groups.iter().map(|g| Line::Provider(door(g)))),
            View::Provider { id, .. } => {
                if let Some(group) = all_groups.into_iter().find(|g| g.provider_id == *id) {
                    lines.push(Line::PageHead(door(&group)));
                    lines.extend(group.models.into_iter().map(|row| model(row, false)));
                }
            }
        }
    }
    Listing { lines, view, foot, total, has_frequent }
}
