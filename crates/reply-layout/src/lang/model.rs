//! What a finished `aurora-ui` page is made of.

use crate::fence::{Block, Item};
use crate::live::Point;
use crate::text::Tone;

#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    pub label: String,
    pub value: String,
    pub note: Option<String>,
    pub tone: Option<Tone>,
    /// A change such as "+14%".
    pub delta: Option<String>,
    pub badge: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: String,
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum InputKind {
    Slider,
    Number,
    Choice(Vec<Choice>),
    Toggle {
        on: Option<String>,
        off: Option<String>,
    },
}

/// A number the reader can change. `id` is the name of its line.
#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    pub id: String,
    pub kind: InputKind,
    pub label: String,
    /// What the model started it at.
    pub start: f64,
    /// What it is now: the reader's setting when it still fits.
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub unit: Option<String>,
    pub caption: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub label: String,
    pub values: Vec<(String, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub label: String,
    pub points: Vec<Point>,
    pub tone: Option<Tone>,
}

/// A point worth naming on a plot.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub label: String,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plot {
    pub title: String,
    pub subtitle: Option<String>,
    pub axis_label: String,
    pub from: f64,
    pub to: f64,
    /// The axis is read at whole numbers.
    pub whole: bool,
    /// Samples per step the reader moves.
    pub stride: usize,
    pub unit: Option<String>,
    pub area: Option<bool>,
    pub bars: bool,
    pub series: Vec<Series>,
    pub marks: Vec<Mark>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub label: String,
    pub value: f64,
    pub shown: String,
    pub tone: Option<Tone>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YesNo {
    Yes,
    No,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub text: String,
    pub mark: Option<YesNo>,
    /// A number against the largest in the grid, 0 to 1.
    pub level: Option<f64>,
    pub tone: Option<Tone>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GridRow {
    pub label: String,
    pub cells: Vec<Cell>,
    pub caption: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    pub item: Item,
    pub tone: Option<Tone>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiagramNode {
    pub title: String,
    pub caption: Option<String>,
    pub tone: Option<Tone>,
    pub badge: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub label: String,
    pub nodes: Vec<DiagramNode>,
}

/// A node's place: column, then row.
pub type NodeAt = (usize, usize);

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub from: NodeAt,
    pub to: NodeAt,
    pub label: Option<String>,
    pub tone: Option<Tone>,
}

/// An http(s) address, already checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub url: String,
    /// The host without `www.`.
    pub host: String,
    pub title: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub key: String,
    pub label: String,
    pub badge: Option<String>,
    pub tone: Option<Tone>,
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PartKind {
    Title(String),
    Link {
        title: String,
        source: Source,
        caption: Option<String>,
        badge: Option<String>,
    },
    Sources(Vec<Source>),
    Text(String),
    Stats {
        title: Option<String>,
        cols: Option<u8>,
        stats: Vec<Stat>,
    },
    Diagram {
        title: String,
        subtitle: Option<String>,
        columns: Vec<Column>,
        edges: Vec<Edge>,
    },
    Controls {
        title: String,
        subtitle: Option<String>,
        cols: Option<u8>,
        inputs: Vec<Input>,
        presets: Vec<Preset>,
    },
    Plot(Plot),
    Split {
        title: String,
        segments: Vec<Segment>,
        total: f64,
    },
    Grid {
        title: String,
        corner: String,
        columns: Vec<String>,
        rows: Vec<GridRow>,
        legend: Option<(String, String)>,
    },
    Chips {
        title: String,
        chips: Vec<Chip>,
    },
    Row {
        parts: Vec<Part>,
        ratios: Option<Vec<f64>>,
    },
    Tabs {
        title: Option<String>,
        tabs: Vec<Tab>,
    },
    Section {
        title: String,
        subtitle: Option<String>,
        badge: Option<String>,
        tone: Option<Tone>,
        open: bool,
        collapsible: bool,
        parts: Vec<Part>,
    },
    Callout {
        title: String,
        body: String,
        tone: Tone,
        badge: Option<String>,
    },
    Divider(Option<String>),
    /// A row part, drawn as the single-block fence of its kind. A flow carries
    /// its title as a heading.
    Block {
        heading: Option<String>,
        block: Block,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub key: String,
    pub kind: PartKind,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub parts: Vec<Part>,
    pub problems: Vec<String>,
    /// Every input the page declares, with its current value.
    pub inputs: Vec<Input>,
}
