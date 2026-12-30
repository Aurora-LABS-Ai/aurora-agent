//! `browser_files`: give a page a file from the project, or save what it
//! offers into the project. Never outside the project, never over a file.
use super::super::NativeBrowser;
use super::{page, text_arg};
use async_trait::async_trait;
use aurora_lib::native::{ToolContext, ToolError, ToolExecutor, ToolSchema};
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(60); // theme-exempt: a download timeout
const LOOK: Duration = Duration::from_millis(200); // theme-exempt: how often the wait looks

pub struct Files(pub Arc<NativeBrowser>);

fn refused(why: impl Into<String>) -> ToolError {
    ToolError::InvalidInput(why.into())
}

/// `given`, which must stay inside `root` however it is written.
pub(super) fn inside(root: &Path, given: &str) -> Result<PathBuf, ToolError> {
    let given = Path::new(given);
    let joined = if given.is_absolute() { given.to_path_buf() } else { root.join(given) };
    if joined.components().any(|c| c == Component::ParentDir) {
        return Err(refused("`path` may not contain `..`"));
    }
    let root = root.canonicalize().map_err(|e| refused(format!("the project folder cannot be read: {e}")))?;
    // The nearest part that exists is resolved, so a link cannot lead outside.
    let mut there = joined.as_path();
    let mut rest = Vec::new();
    while !there.exists() {
        rest.push(there.file_name().ok_or_else(|| refused("`path` is not a file path"))?.to_owned());
        there = there.parent().ok_or_else(|| refused("`path` is not a file path"))?;
    }
    let mut real = there.canonicalize().map_err(|e| refused(e.to_string()))?;
    real.extend(rest.into_iter().rev());
    if !real.starts_with(&root) {
        return Err(refused("`path` must be inside the project"));
    }
    // Windows' `\\?\` form is not something CEF takes.
    Ok(PathBuf::from(real.to_string_lossy().trim_start_matches(r"\\?\")))
}

#[async_trait]
impl ToolExecutor for Files {
    fn name(&self) -> &str {
        "browser_files"
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "browser_files".into(),
            description: "Upload a project file into a page's file field, or download into the project. `upload`: `selector` of the file input and `path`. `download`: `url` of the file and `path` to save it as. Paths are inside the project; an existing file is never overwritten.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["action", "path"],
                "properties": {
                    "action": { "type": "string", "enum": ["upload", "download"] },
                    "path": { "type": "string" },
                    "selector": { "type": "string" },
                    "url": { "type": "string" }
                }
            }),
        }
    }

    fn requires_permission(&self) -> bool {
        true
    }

    async fn execute(&self, input: Value, context: &ToolContext) -> Result<String, ToolError> {
        let page = page(&self.0)?;
        let root = context.workspace_root.as_deref().ok_or_else(|| refused("this conversation has no project folder"))?;
        let given = text_arg(&input, "path").ok_or_else(|| refused("`path` is required"))?;
        let path = inside(root, given)?;
        match text_arg(&input, "action") {
            Some("upload") => {
                if !path.is_file() {
                    return Err(refused(format!("no such file: {given}")));
                }
                let selector = text_arg(&input, "selector").ok_or_else(|| refused("upload needs `selector`"))?;
                let failed = ToolError::Execution;
                let document = page.devtools("DOM.getDocument", json!({ "depth": 0 })).await.map_err(failed)?;
                let found = page
                    .devtools("DOM.querySelector", json!({ "nodeId": document["root"]["nodeId"], "selector": selector }))
                    .await
                    .map_err(failed)?;
                if found["nodeId"].as_i64().unwrap_or(0) == 0 {
                    return Err(refused(format!("nothing matches {selector}")));
                }
                page.devtools("DOM.setFileInputFiles", json!({ "nodeId": found["nodeId"], "files": [path.to_string_lossy()] }))
                    .await
                    .map_err(failed)?;
                Ok(format!("Gave {given} to {selector}."))
            }
            Some("download") => {
                if path.exists() {
                    return Err(refused(format!("{given} exists already; choose another name")));
                }
                let address = text_arg(&input, "url").ok_or_else(|| refused("download needs `url`"))?;
                if !address.starts_with("http://") && !address.starts_with("https://") && !address.starts_with("data:") {
                    return Err(refused("only http, https and data addresses can be downloaded"));
                }
                if let Some(folder) = path.parent() {
                    std::fs::create_dir_all(folder).map_err(|e| ToolError::Execution(e.to_string()))?;
                }
                page.download(address, path.clone());
                let started = Instant::now();
                while started.elapsed() < WAIT && !context.cancel_token.is_cancelled() {
                    if let Some(complete) = page.downloaded(&path) {
                        return if complete {
                            let size = std::fs::metadata(&path).map_or(0, |m| m.len());
                            Ok(format!("Saved {given} ({size} bytes)."))
                        } else {
                            Err(ToolError::Execution("the download stopped before the end".into()))
                        };
                    }
                    tokio::time::sleep(LOOK).await;
                }
                Err(ToolError::Execution("nothing was downloaded in 60 s; the address may show a page instead of a file".into()))
            }
            _ => Err(refused("`action` is upload or download")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::inside;

    #[test]
    fn a_path_cannot_leave_the_project() {
        let root = std::env::temp_dir();
        assert!(inside(&root, "a/new/file.txt").is_ok());
        assert!(inside(&root, "../x").is_err());
        assert!(inside(&root, "C:/Windows/notepad.exe").is_err());
    }
}
