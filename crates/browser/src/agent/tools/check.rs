//! `browser_check`: the agent looks over its own work — what went wrong on the
//! page, what jumped, what was slow.
use super::super::redact;
use super::super::NativeBrowser;
use super::page;
use async_trait::async_trait;
use aurora_lib::native::{BrowserPages as _, ToolContext, ToolError, ToolExecutor, ToolSchema};
use serde_json::{json, Value};
use std::sync::Arc;

pub struct Check(pub Arc<NativeBrowser>);

/// Read in the page: what Chromium recorded about this load.
const MEASURE: &str = r#"(async () => {
  const read = (type) => new Promise((done) => {
    const seen = [];
    let watch;
    try {
      watch = new PerformanceObserver((list) => seen.push(...list.getEntries()));
      watch.observe({ type, buffered: true });
    } catch (e) { return done(seen); }
    setTimeout(() => { watch.disconnect(); done(seen); }, 100);
  });
  const name = (node) => !node || !node.tagName ? '?' : node.tagName.toLowerCase() + (node.id ? '#' + node.id : '');
  const shifts = (await read('layout-shift')).filter((s) => !s.hadRecentInput);
  const long = await read('longtask');
  const paint = performance.getEntriesByType('paint').map((p) => p.name + ' ' + Math.round(p.startTime) + ' ms');
  const nav = performance.getEntriesByType('navigation')[0];
  const slow = performance.getEntriesByType('resource').sort((a, b) => b.duration - a.duration).slice(0, 5)
    .map((r) => Math.round(r.duration) + ' ms ' + r.name.split('?')[0].slice(-80));
  return {
    layoutShift: Math.round(shifts.reduce((sum, s) => sum + s.value, 0) * 1000) / 1000,
    jumped: [...new Set(shifts.flatMap((s) => (s.sources || []).map((x) => name(x.node))))].slice(0, 8),
    longTasks: long.length,
    longestTaskMs: Math.round(Math.max(0, ...long.map((t) => t.duration))),
    paint,
    loadedMs: nav ? Math.round(nav.loadEventEnd) : null,
    slowest: slow,
  };
})()"#;

#[async_trait]
impl ToolExecutor for Check {
    fn name(&self) -> &str {
        "browser_check"
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "browser_check".into(),
            description: "Check the current page after changing it: script errors, failed requests, content that jumped while loading (layout shift), long tasks that freeze it, and the slowest files. One call, no arguments.".into(),
            input_schema: json!({ "type": "object", "properties": {} }),
        }
    }

    fn concurrency_safe(&self) -> bool {
        true
    }

    async fn execute(&self, _input: Value, context: &ToolContext) -> Result<String, ToolError> {
        let page = page(&self.0)?;
        let failed: Vec<String> = page
            .requests()
            .iter()
            .filter(|r| r.is_failure())
            .take(10)
            .map(|r| format!("{} {}", r.status.map_or_else(|| r.failed.clone().unwrap_or_default(), |s| s.to_string()), redact::url(&r.url)))
            .collect();
        let errors = self.0.get_console_logs("", Some("error"), None).await.map_err(ToolError::Execution)?;
        let _ = context;
        let errors: Vec<String> = errors
            .value
            .as_ref()
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .take(10)
            .map(|e| redact::body(e["message"].as_str().unwrap_or_default()))
            .collect();
        let measured = self
            .0
            .devtools_evaluate("", MEASURE, 10_000)
            .await
            .map_err(ToolError::Execution)?;
        let list = |items: &[String]| if items.is_empty() { "none".into() } else { format!("\n- {}", items.join("\n- ")) };
        Ok(format!(
            "Script errors: {}\nFailed requests: {}\nMeasured: {measured}\n(layoutShift above 0.1 is visible jumping; a task over 50 ms delays input.)",
            list(&errors),
            list(&failed),
        ))
    }
}
