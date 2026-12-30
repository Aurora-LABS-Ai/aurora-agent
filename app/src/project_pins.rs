//! Pinned projects stay at the top of the list, whatever its order
//! (`lib/workspace/project-order.ts`). They are read from today's saved list;
//! a change made here is kept in this window's own folder, as every
//! preference of this window is (`guarded_host/open.rs`).

use gpui_kit::Context;
use serde_json::{json, Value};

use crate::{app_log, guarded_host::Guarded, shell::Shell};

/// Today's key; the value is a JSON array of folders.
const KEY: &str = "agw-rail-pinned-projects";

fn listed(saved: &Value) -> Vec<String> {
    saved["values"][KEY]
        .as_str()
        .and_then(|words| serde_json::from_str(words).ok())
        .unwrap_or_default()
}

impl Shell {
    pub fn read_project_pins(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.engine.link() else {
            return;
        };
        let host = Guarded::open(link, self.options.log_commands);
        cx.spawn(async move |this, cx| {
            let saved = host.call("client_prefs_get", json!({})).await;
            let _ = this.update(cx, |this, cx| match saved {
                Ok(saved) => {
                    this.rail.pinned_projects = listed(&saved);
                    cx.notify();
                }
                Err(error) => app_log::warn(&format!("the pinned projects were not read: {error}")),
            });
        })
        .detach();
    }

    pub fn toggle_project_pin(&mut self, root: &str, cx: &mut Context<Self>) {
        self.rail.toggle_pin(root);
        cx.notify();
        let Some(link) = self.engine.link() else {
            return;
        };
        let host = Guarded::open(link, self.options.log_commands);
        let value = json!(self.rail.pinned_projects).to_string();
        cx.spawn(async move |this, cx| {
            let saved = host
                .call("client_prefs_save", json!({ "entries": [[KEY, value]] }))
                .await;
            if let Err(error) = saved {
                let _ = this.update(cx, |this, cx| {
                    this.fail(format!("The pin was not kept. {error}"), cx)
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todays_saved_list_is_read_and_anything_else_is_none() {
        let saved = json!({ "values": { KEY: r#"["E:\\shop"]"# } });
        assert_eq!(listed(&saved), [r"E:\shop"]);
        assert!(listed(&json!({ "values": { KEY: "no" } })).is_empty());
        assert!(listed(&Value::Null).is_empty());
    }
}
