//! What the engine says a chat made, and the words for it.

use std::sync::Arc;

use aurora_host::Host;
use serde::Deserialize;
use serde_json::json;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Html,
    Svg,
    Markdown,
    Mermaid,
    React,
    Report,
    Image,
    /// Anything a newer engine writes: shown as its plain text.
    #[default]
    #[serde(other)]
    Text,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Html => "Design",
            Self::Svg => "Graphic",
            Self::Markdown => "Document",
            Self::Mermaid => "Diagram",
            Self::React => "Interactive",
            Self::Report => "Report",
            Self::Image => "Image",
            Self::Text => "Text",
        }
    }

    pub fn icon(self) -> aurora_ui::Name {
        use aurora_ui::Name;
        match self {
            Self::Html | Self::Svg => Name::Palette,
            Self::Markdown => Name::Book,
            Self::Mermaid => Name::WorkspaceTree,
            Self::React => Name::Layers,
            Self::Report => Name::BookOpen,
            Self::Image => Name::Image,
            Self::Text => Name::FileRead,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Markdown | Self::Report => "md",
            Self::Mermaid => "mmd",
            Self::React => "tsx",
            Self::Html => "html",
            Self::Svg => "svg",
            Self::Image => "png",
            Self::Text => "txt",
        }
    }

    /// The language of its source, for colouring.
    pub fn language(self) -> &'static str {
        match self {
            Self::Markdown | Self::Report => "markdown",
            Self::React => "tsx",
            Self::Html => "html",
            Self::Svg => "xml",
            Self::Image => "json",
            Self::Mermaid | Self::Text => "text",
        }
    }

    /// Whether there is something to look at besides the source.
    pub fn has_preview(self) -> bool {
        self != Self::Text
    }

    /// Needs a web engine to be seen as made.
    pub fn is_live(self) -> bool {
        matches!(self, Self::Html | Self::React | Self::Mermaid)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Version {
    pub tag: String,
    pub content: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Record {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub versions: Vec<Version>,
}

impl Record {
    pub fn latest(&self) -> Option<&Version> {
        self.versions.last()
    }

    /// The version with `tag`, or the newest.
    pub fn version(&self, tag: Option<&str>) -> Option<&Version> {
        tag.and_then(|tag| self.versions.iter().find(|v| v.tag == tag))
            .or_else(|| self.latest())
    }

    pub fn facts(&self) -> String {
        let mut facts = self.kind.label().to_string();
        if let Some(latest) = self.latest() {
            facts.push_str(&format!(" · {}", latest.tag));
        }
        if self.versions.len() > 1 {
            facts.push_str(&format!(" · {} versions", self.versions.len()));
        }
        facts
    }

    /// `None` when `query` is nowhere in it; else the line it was found on
    /// (empty when the title matched).
    pub fn matches(&self, query: &str) -> Option<String> {
        let query = query.trim().to_lowercase();
        if query.is_empty() || self.title.to_lowercase().contains(&query) {
            return Some(String::new());
        }
        // A picture's content is a record about it; search its prompt only.
        let text = match (self.kind, self.latest()) {
            (Kind::Image, Some(v)) => Picture::read(&v.content).and_then(|p| p.prompt),
            (_, Some(v)) => Some(v.content.clone()),
            (_, None) => None,
        }?;
        text.lines()
            .find(|line| line.to_lowercase().contains(&query))
            .map(|line| line.trim().to_string())
    }

    /// A file name for a saved copy.
    pub fn file_name(&self, extension: &str) -> String {
        let name: String = self
            .title
            .chars()
            .map(|c| {
                if c.is_control() || "<>:\"/\\|?*".contains(c) {
                    '-'
                } else {
                    c
                }
            })
            .take(80)
            .collect();
        let name = name.trim().trim_end_matches('.').trim();
        let name = if name.is_empty() { &self.id } else { name };
        format!("{name}.{extension}")
    }
}

/// The record a generated picture's content holds.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Picture {
    pub asset: String,
    pub path: String,
    pub media_type: String,
    pub width: u32,
    pub height: u32,
    pub source: String,
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub parent: Option<String>,
}

impl Picture {
    pub fn read(content: &str) -> Option<Self> {
        let picture: Self = serde_json::from_str(content).ok()?;
        (!picture.path.trim().is_empty()).then_some(picture)
    }

    pub fn facts(&self) -> Vec<(&'static str, String)> {
        let source = match self.source.as_str() {
            "edited" => "Edited from another picture",
            "attached" => "Attached by you",
            _ => "Generated from a prompt",
        };
        let mut facts = vec![("How it got here", source.to_string())];
        if let Some(parent) = &self.parent {
            facts.push(("Started from", parent.clone()));
        }
        if self.width > 0 {
            facts.push(("Size", format!("{} × {}", self.width, self.height)));
        }
        facts.push(("Format", self.media_type.clone()));
        facts.push(("File", self.asset.clone()));
        facts.extend(self.model.clone().map(|m| ("Model", m)));
        facts.extend(self.provider.clone().map(|p| ("Provider", p)));
        facts
    }
}

/// Everything a chat made, and the version picked last.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Bundle {
    pub artifacts: Vec<Record>,
    pub selected_artifact_id: Option<String>,
    pub selected_version_tag: Option<String>,
}

/// The error is the engine's own text.
pub async fn load(host: Arc<dyn Host>, chat: String) -> Result<Bundle, String> {
    let answer = host
        .call("thread_artifact_list", json!({ "threadId": chat }))
        .await?;
    serde_json::from_value(answer)
        .map_err(|error| format!("The list of documents could not be read: {error}"))
}
