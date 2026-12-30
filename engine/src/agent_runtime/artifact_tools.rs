//! `present_artifact`, `read_artifact` and `canvas_screenshot` for a client with no
//! web page (the native window). In today's desktop app the window's own code runs
//! them (`services/tools/aurora-tools.ts`); this is the same behaviour and the same
//! result text, saving through [`super::artifacts`]. A picture is taken with the
//! camera the window gave ([`CanvasCamera`]).
//!
//! Mermaid and React sources must be drawn or compiled before they are saved,
//! and only a web engine can do that, so both are refused here with the reason.

use std::sync::Arc;

use async_trait::async_trait;
use serde::Serialize;
use serde_json::{json, Value};

use super::api_client::ToolSchema;
use super::artifacts::{
    load_bundle_unlocked, lock_artifacts, upsert, ArtifactKind, ArtifactRecord,
    ArtifactTextPatch, ArtifactUpsertRequest, ArtifactVersion, ThreadArtifactBundle,
};
use super::ipc::AllowedTool;
use super::session_store::{screenshots_dir_in, SessionStore};
use super::tool_executor::{ToolContext, ToolError, ToolExecutor, ToolRegistry};
use crate::services::canvas_picture::{self, CanvasCamera};

const PRESENT: &str = "present_artifact";
const READ: &str = "read_artifact";
const LOOK: &str = "canvas_screenshot";

/// Run the document tools in the engine for this turn, in the slots the
/// turn already has, with the same definitions the model was given, and answer
/// the canvas guide with this window's own.
///
/// The definitions stay byte for byte what every client sends: they are the
/// start of the cached request, and a conversation moves between the windows
/// and the terminal. What this window's canvas does differently is said in the
/// message's source note (`turn_driver::client_note`) and in the guide's answer.
pub fn run_in_engine(registry: &ToolRegistry, tools: &[AllowedTool], store: &Arc<SessionStore>) {
    for tool in tools.iter().filter(|t| matches!(t.name.as_str(), PRESENT | READ | LOOK)) {
        if registry.get(&tool.name).is_some() {
            registry.register(Arc::new(ArtifactTool {
                tool: tool.clone(),
                store: store.clone(),
            }));
        }
    }
    let guide = crate::tools::canvas::NativeCanvasGuidelines;
    if registry.get(guide.name()).is_some() {
        registry.register(Arc::new(guide));
    }
}

struct ArtifactTool {
    tool: AllowedTool,
    store: Arc<SessionStore>,
}

#[async_trait]
impl ToolExecutor for ArtifactTool {
    fn name(&self) -> &str {
        &self.tool.name
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: self.tool.name.clone(),
            description: self.tool.description.clone(),
            input_schema: self.tool.parameters.clone(),
        }
    }

    async fn execute(&self, input: Value, context: &ToolContext) -> Result<String, ToolError> {
        let (store, thread) = (self.store.clone(), context.thread_id.clone());
        if self.tool.name == LOOK {
            return look(&store, &thread, &input, canvas_picture::camera().as_deref())
                .await
                .map_err(ToolError::Execution);
        }
        let presenting = self.tool.name == PRESENT;
        tokio::task::spawn_blocking(move || {
            if presenting {
                present(&store, &thread, &input)
            } else {
                read(&store, &thread, &input)
            }
        })
        .await
        .map_err(|error| ToolError::Execution(format!("the document task failed: {error}")))?
        .map_err(ToolError::Execution)
    }
}

/// A string field, trimmed; empty when absent or not a string.
fn text<'a>(input: &'a Value, key: &str) -> &'a str {
    input[key].as_str().map_or("", str::trim)
}

/// The new name of a field, else its pre-rename spelling.
fn either<'a>(input: &'a Value, new: &str, old: &str) -> &'a Value {
    match &input[new] {
        Value::Null => &input[old],
        value => value,
    }
}

fn patches_of(input: &Value) -> Result<Option<Vec<ArtifactTextPatch>>, String> {
    let entries = match &input["patches"] {
        Value::Null => return Ok(None),
        Value::Array(entries) => entries,
        _ => return Err("present_artifact: patches must be an array".to_string()),
    };
    let patch = |(at, entry): (usize, &Value)| {
        let wrong = |what: &str| format!("present_artifact: patches[{at}]{what}");
        if !entry.is_object() {
            return Err(wrong(" must be an object"));
        }
        let find = entry["find"].as_str().filter(|f| !f.is_empty());
        let replace = entry["replace"].as_str();
        let all = match &entry["all"] {
            Value::Null => false,
            Value::Bool(all) => *all,
            _ => return Err(wrong(".all must be a boolean")),
        };
        Ok(ArtifactTextPatch {
            find: find.ok_or_else(|| wrong(".find is required"))?.to_string(),
            replace: replace.ok_or_else(|| wrong(".replace must be a string"))?.to_string(),
            all,
        })
    };
    entries.iter().enumerate().map(patch).collect::<Result<_, _>>().map(Some)
}

/// The fields in the order today's result has them.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Presented<'a> {
    success: bool,
    artifact_id: &'a str,
    title: &'a str,
    kind: &'a str,
    version_tag: Option<String>,
    message: String,
}

fn present(store: &SessionStore, thread: &str, input: &Value) -> Result<String, String> {
    let artifact_id = text(input, "artifactId");
    let title = either(input, "artifactTitle", "title").as_str().map_or("", str::trim);
    let kind_name = either(input, "artifactKind", "kind").as_str().unwrap_or_default();
    let kind = match kind_name {
        "html" => Some(ArtifactKind::Html),
        "svg" => Some(ArtifactKind::Svg),
        "markdown" => Some(ArtifactKind::Markdown),
        "mermaid" => Some(ArtifactKind::Mermaid),
        "react" => Some(ArtifactKind::React),
        "report" => Some(ArtifactKind::Report),
        _ => None,
    };
    let (Some(kind), false, false) = (kind, artifact_id.is_empty(), title.is_empty()) else {
        return Err(
            "present_artifact: artifactId, artifactTitle, and artifactKind (html|svg|markdown|mermaid|react|report) are required"
                .to_string(),
        );
    };
    let content = match &input["content"] {
        Value::Null => None,
        Value::String(content) if content.trim().is_empty() => {
            return Err("present_artifact: content cannot be empty".to_string())
        }
        Value::String(content) => Some(content.clone()),
        _ => return Err("present_artifact: content must be a string".to_string()),
    };
    let base_version_tag = text(input, "baseVersionTag");
    let patches = patches_of(input)?.unwrap_or_default();
    let has_patch_update = !base_version_tag.is_empty() && !patches.is_empty();
    if content.is_some() == has_patch_update {
        return Err(
            "present_artifact: provide either content, or baseVersionTag with one or more patches, but not both"
                .to_string(),
        );
    }
    if let Some(what) = match kind {
        ArtifactKind::Mermaid => Some("Mermaid"),
        ArtifactKind::React => Some("React"),
        _ => None,
    } {
        return Err(format!(
            "present_artifact: nothing was saved. This window's canvas does not run {what}. Something with its own \
             look or behaviour is artifactKind \"html\", short to write with the kit's pieces; a diagram or an \
             explanation is \"markdown\" with one `aurora-ui` fence. Call canvas_guidelines here for how."
        ));
    }
    let content = content.map(|content| match kind {
        ArtifactKind::Markdown => in_its_fence(content),
        _ => content,
    });

    let patching = content.is_none();
    let bundle = upsert(
        store,
        ArtifactUpsertRequest {
            thread_id: thread.to_string(),
            artifact_id: artifact_id.to_string(),
            title: title.to_string(),
            kind,
            content,
            base_version_tag: patching.then(|| base_version_tag.to_string()),
            patches: if patching { patches } else { Vec::new() },
            validated: false,
            keep_selection: false,
        },
    )?;
    let version_tag = bundle
        .artifacts
        .iter()
        .find(|a| a.id == artifact_id)
        .and_then(|a| a.versions.last())
        .map(|v| v.tag.clone())
        .or(bundle.selected_version_tag);
    let message = match &version_tag {
        Some(tag) => format!("Presented {title} ({tag}) in Canvas"),
        None => format!("Presented {title} in Canvas"),
    };
    serde_json::to_string(&Presented {
        success: true,
        artifact_id,
        title,
        kind: kind_name,
        version_tag,
        message,
    })
    .map_err(|error| format!("present_artifact: {error}"))
}

/// A page sent as nothing but its parts gets the fence it is read by.
fn in_its_fence(content: String) -> String {
    let start = content.trim_start();
    let parts_only = start.strip_prefix("root").is_some_and(|rest| {
        rest.trim_start().strip_prefix('=').is_some_and(|rest| rest.trim_start().starts_with("Page("))
    });
    if parts_only && !content.contains("```") {
        format!("```aurora-ui\n{}\n```\n", content.trim())
    } else {
        content
    }
}

/// Matching lines with `around` lines each side, touching ranges joined.
fn excerpts(content: &str, query: &str, around: usize) -> Vec<Value> {
    let lines: Vec<&str> = content.split('\n').collect();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (at, _) in lines.iter().enumerate().filter(|(_, line)| line.contains(query)) {
        let start = at.saturating_sub(around);
        let end = (at + around).min(lines.len() - 1);
        let full = ranges.len() >= 20;
        match ranges.last_mut() {
            Some(previous) if start <= previous.1 + 1 => previous.1 = end,
            _ if !full => ranges.push((start, end)),
            _ => {}
        }
    }
    ranges
        .into_iter()
        .map(|(start, end)| {
            json!({ "startLine": start + 1, "endLine": end + 1, "content": lines[start..=end].join("\n") })
        })
        .collect()
}

fn kind_name(artifact: &ArtifactRecord) -> Value {
    serde_json::to_value(artifact.kind).unwrap_or(Value::Null)
}

fn read(store: &SessionStore, thread: &str, input: &Value) -> Result<String, String> {
    let artifact_id = text(input, "artifactId");
    let version_tag = text(input, "versionTag");
    let query = input["query"].as_str().unwrap_or_default();
    let context = match &input["contextLines"] {
        Value::Null => Some(2),
        Value::String(n) => n.trim().parse::<u64>().ok(),
        n => n.as_u64(),
    };
    let Some(context) = context.filter(|n| *n <= 20) else {
        return Err("read_artifact: contextLines must be an integer from 0 to 20".to_string());
    };

    let bundle = {
        let _guard = lock_artifacts()?;
        load_bundle_unlocked(store, thread)?
    };
    // With no id it lists what the conversation has, so an old artifact is
    // reachable without remembering its id.
    if artifact_id.is_empty() {
        let artifacts: Vec<Value> = bundle
            .artifacts
            .iter()
            .map(|a| {
                json!({ "artifactId": a.id, "title": a.title, "kind": kind_name(a),
                    "latestVersionTag": a.versions.last().map(|v| &v.tag),
                    "versionCount": a.versions.len() })
            })
            .collect();
        let message = if artifacts.is_empty() {
            "This conversation has no Canvas artifacts yet."
        } else {
            "Call read_artifact again with one of these artifactId values to read its source."
        };
        return Ok(json!({ "success": true, "artifacts": artifacts, "message": message }).to_string());
    }

    let (artifact, version) = named(READ, &bundle, artifact_id, version_tag)?;
    let mut answer = json!({ "success": true, "artifactId": artifact_id, "title": artifact.title,
        "kind": kind_name(artifact), "versionTag": version.tag });
    if query.is_empty() {
        answer["content"] = json!(version.content);
    } else {
        answer["query"] = json!(query);
        answer["excerpts"] = json!(excerpts(&version.content, query, context as usize));
    }
    Ok(answer.to_string())
}

/// The document and version a tool was asked for; the newest with no version named.
fn named<'a>(
    tool: &str,
    bundle: &'a ThreadArtifactBundle,
    artifact_id: &str,
    version_tag: &str,
) -> Result<(&'a ArtifactRecord, &'a ArtifactVersion), String> {
    let Some(artifact) = bundle.artifacts.iter().find(|a| a.id == artifact_id) else {
        let known: Vec<&str> = bundle.artifacts.iter().map(|a| a.id.as_str()).collect();
        return Err(if known.is_empty() {
            format!("{tool}: artifact '{artifact_id}' does not exist; this conversation has no artifacts yet")
        } else {
            format!(
                "{tool}: artifact '{artifact_id}' does not exist. This conversation has: {}",
                known.join(", ")
            )
        });
    };
    let version = if version_tag.is_empty() {
        artifact.versions.last()
    } else {
        artifact.versions.iter().find(|v| v.tag == version_tag)
    };
    let Some(version) = version else {
        let wanted = if version_tag.is_empty() { "latest" } else { version_tag };
        return Err(format!("{tool}: version '{wanted}' does not exist for '{artifact_id}'"));
    };
    Ok((artifact, version))
}

/// `canvas_screenshot`: a saved canvas drawn out of sight and photographed. It
/// need not be open, and nothing on the person's screen moves. A text document
/// has nothing to photograph; what could not be drawn of its layout parts is said.
async fn look(
    store: &Arc<SessionStore>,
    thread: &str,
    input: &Value,
    camera: Option<&dyn CanvasCamera>,
) -> Result<String, String> {
    let artifact_id = text(input, "artifactId");
    if artifact_id.is_empty() {
        return Err(format!("{LOOK}: artifactId is required"));
    }
    let bundle = {
        let (store, thread) = (store.clone(), thread.to_owned());
        tokio::task::spawn_blocking(move || {
            let _guard = lock_artifacts()?;
            load_bundle_unlocked(&store, &thread)
        })
        .await
        .map_err(|error| format!("{LOOK}: the documents were not read: {error}"))??
    };
    let (artifact, version) = named(LOOK, &bundle, artifact_id, text(input, "versionTag"))?;
    let (title, tag) = (&artifact.title, &version.tag);
    let Some(camera) = camera else {
        return Err(format!("{LOOK}: this window cannot draw a canvas out of sight. Nothing was photographed."));
    };
    if !matches!(artifact.kind, ArtifactKind::Html | ArtifactKind::Svg) {
        let problems = camera.problems(&version.content);
        let drawn = if problems.is_empty() {
            "Everything in it could be drawn.".to_string()
        } else {
            format!("These parts of it could not be drawn as written:\n- {}", problems.join("\n- "))
        };
        return Ok(format!(
            "“{title}” {tag} is a text document, so there is no picture of it; read_artifact returns its source. {drawn}"
        ));
    }
    let asked = match &input["width"] {
        Value::String(n) => n.trim().parse::<u64>().ok(),
        n => n.as_u64(),
    };
    let width = asked
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(canvas_picture::DEFAULT_WIDTH)
        .clamp(canvas_picture::MIN_WIDTH, canvas_picture::MAX_WIDTH);
    let shots = camera
        .photograph(&version.content, artifact.kind == ArtifactKind::Svg, width)
        .await
        .map_err(|error| format!("{LOOK}: “{title}” {tag} was not photographed: {error}"))?;
    let folder = screenshots_dir_in(store.dir(), thread, store.layout());
    canvas_picture::result_of_designs(&shots, title, tag, width, Some(&folder))
}

#[cfg(test)]
#[path = "artifact_tools_tests.rs"]
mod tests;
