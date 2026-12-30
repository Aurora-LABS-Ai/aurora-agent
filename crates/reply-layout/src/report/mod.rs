//! An `aurora-report` (today's `canvas-sdk/reporting`): records, filters and
//! sections of metrics, charts, tables and words. [`read`] never refuses a
//! report that is JSON: what it cannot understand it writes out as words and
//! names in `problems`, so nothing goes missing.

mod data;
mod read;
mod words;

pub use data::{
    aggregate, domain, filter_rows, format_value, label_of, numeric_axis, points, Axis,
    FilterValue, Point,
};
pub use read::read;
pub use words::{to_markdown, value_words};

use crate::text::Tone;

/// One record of the report's data.
pub type Row = serde_json::Map<String, serde_json::Value>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Style {
    #[default]
    Number,
    Currency,
    Percent,
    Bytes,
    Duration,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Format {
    pub style: Style,
    pub currency: Option<String>,
    pub digits: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Aggregate {
    #[default]
    Sum,
    Count,
    Average,
    Min,
    Max,
    Distinct,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Metric {
    pub label: String,
    pub field: Option<String>,
    pub aggregate: Aggregate,
    pub format: Format,
    pub previous: Option<f64>,
    pub note: Option<String>,
    pub tone: Option<Tone>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ChartKind {
    Column,
    Bar,
    Line,
    Area,
    StackedColumn,
    StackedBar,
    Donut,
    Scatter,
    Heatmap,
    Funnel,
}

impl ChartKind {
    pub const ALL: [(&'static str, ChartKind); 10] = [
        ("column", Self::Column),
        ("bar", Self::Bar),
        ("line", Self::Line),
        ("area", Self::Area),
        ("stacked-column", Self::StackedColumn),
        ("stacked-bar", Self::StackedBar),
        ("donut", Self::Donut),
        ("scatter", Self::Scatter),
        ("heatmap", Self::Heatmap),
        ("funnel", Self::Funnel),
    ];
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub title: String,
    pub kind: ChartKind,
    pub x: String,
    pub y: Vec<String>,
    pub format: Format,
    pub x_label: Option<String>,
    pub y_label: Option<String>,
    pub aggregate: Aggregate,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub key: String,
    pub label: String,
    pub format: Format,
    pub total: Option<Aggregate>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub title: String,
    pub columns: Vec<Column>,
    pub page_size: usize,
    pub searchable: bool,
    pub details: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub title: String,
    pub detail: Option<String>,
    pub when: Option<String>,
    /// `Pending`, `In progress`, `Done`, `Blocked`, or the word as written.
    pub status: Option<String>,
    pub children: Vec<Item>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outline {
    List,
    Steps,
    Timeline,
    Tree,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Metrics(Vec<Metric>),
    Chart(Chart),
    Table(Table),
    Text(String),
    Note {
        title: Option<String>,
        text: String,
        tone: Option<Tone>,
    },
    Facts(Vec<(String, String)>),
    Outline {
        kind: Outline,
        items: Vec<Item>,
    },
    /// Something this reader does not know, written out.
    Words(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub title: Option<String>,
    pub description: Option<String>,
    /// Sections with a view switch together; the others always show.
    pub view: Option<String>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FilterKind {
    Select,
    Multi,
    Search,
    Range,
    Date,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    pub field: String,
    pub label: String,
    pub kind: FilterKind,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub title: String,
    pub subtitle: Option<String>,
    pub source: Option<String>,
    pub rows: Vec<Row>,
    pub filters: Vec<Filter>,
    pub sections: Vec<Section>,
    pub problems: Vec<String>,
}

impl Report {
    /// The view switch's labels, in the order they appear.
    pub fn views(&self) -> Vec<&str> {
        let mut views: Vec<&str> = Vec::new();
        for view in self.sections.iter().filter_map(|s| s.view.as_deref()) {
            if !views.contains(&view) {
                views.push(view);
            }
        }
        views
    }
}
