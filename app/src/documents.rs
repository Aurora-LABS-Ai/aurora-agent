//! The Canvas and the transcript's parts that need the engine: documents as
//! side panel tabs, shown inside replies, and "Stop waiting".

use aurora_chat_model::{ChatEvent, Item, ToolStatus};
use aurora_panels::{Dock, Id, Kind, Tab};
use gpui_kit::{App, Context, Entity, Window};
use serde_json::json;

use crate::{app_log, guarded_host::Guarded, shell::Shell};

/// A tool whose result means a document was made or changed.
pub fn made_a_document(event: &ChatEvent) -> bool {
    let ChatEvent::ItemUpsert { item: Item::Tool { status, call, .. }, .. } = event else {
        return false;
    };
    *status == ToolStatus::Done
        && matches!(call.tool.as_ref(), "present_artifact" | "generate_image")
}

/// The tab of a document that was just made for the side panel. Only its first
/// version: a later one shows in the tab that is there, and a person who closed
/// it is not given it again and again.
pub fn just_made(event: &ChatEvent) -> Option<Tab> {
    let ChatEvent::ItemUpsert { chat_id, item: Item::Tool { status, call, .. } } = event else {
        return None;
    };
    if *status != ToolStatus::Done || call.tool != "present_artifact" {
        return None;
    }
    let made: serde_json::Value = serde_json::from_str(call.result.as_deref()?).ok()?;
    let asked: serde_json::Value = serde_json::from_str(&call.args).ok()?;
    if made["success"] != true || made["versionTag"] != "v1" || asked["artifactPlacement"] == "inline" {
        return None;
    }
    Some(Tab {
        key: made["artifactId"].as_str()?.to_owned(),
        title: made["title"].as_str()?.to_owned(),
        parent: Some(chat_id.clone()),
        ..Tab::panel(Kind::Artifact)
    })
}

/// The tab to leave for when the shown one is a document of another chat.
/// `None` when the shown tab may stay; `Some(None)` when nothing else is open.
pub fn leave_document(
    tabs: &[(Id, Kind, Option<String>)],
    active: Option<Id>,
    chat: &str,
) -> Option<Option<Id>> {
    let foreign = |kind: Kind, parent: &Option<String>| {
        kind == Kind::Artifact && parent.as_deref() != Some(chat)
    };
    let shown = tabs.iter().find(|(id, ..)| Some(*id) == active)?;
    if !foreign(shown.1, &shown.2) {
        return None;
    }
    let others = || tabs.iter().filter(|(_, kind, parent)| !foreign(*kind, parent));
    Some(
        others()
            .find(|(_, kind, _)| *kind == Kind::Canvas)
            .or_else(|| others().next())
            .map(|(id, ..)| *id),
    )
}

/// Open a document from the Canvas list in its own tab.
pub fn open_in_tabs(dock: &Entity<Dock>, cx: &mut App) {
    let dock = dock.downgrade();
    aurora_canvas::on_open(
        move |document, window, cx| {
            let tab = Tab {
                key: document.artifact,
                title: document.title,
                parent: Some(document.chat),
                ..Tab::panel(Kind::Artifact)
            };
            if let Err(error) = dock.update(cx, |dock, cx| dock.open(tab, window, cx)) {
                app_log::warn(&format!("that document was not opened: {error}"));
            }
        },
        cx,
    );
}

impl Shell {
    pub fn keep_documents_with_chat(
        &mut self,
        chat: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dock) = self.dock.clone() else {
            return;
        };
        let (tabs, active) = {
            let dock = dock.read(cx);
            let tabs: Vec<_> = dock
                .tabs()
                .map(|(id, tab)| (*id, tab.kind, tab.parent.clone()))
                .collect();
            (tabs, dock.active())
        };
        match leave_document(&tabs, active, chat) {
            Some(Some(next)) => dock.update(cx, |dock, cx| dock.select(next, window, cx)),
            Some(None) => dock.update(cx, |dock, cx| dock.hide(cx)),
            None => {}
        }
    }

    /// "Stop waiting" on a call that only waits.
    pub fn stop_waiting(&mut self, chat: String, call: String, cx: &mut Context<Self>) {
        let Some(link) = self.engine.link() else {
            return;
        };
        let host = Guarded::open(link, self.options.log_commands);
        cx.spawn(async move |this, cx| {
            let args = json!({ "threadId": chat, "callId": call });
            if let Err(error) = host.call("agent_stop_waiting", args).await {
                let _ = this.update(cx, |this, cx| {
                    this.fail(format!("The wait was not stopped. {error}"), cx)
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
    fn a_new_document_opens_beside_its_chat_once() {
        let made = |status, args: &str, result: &str| ChatEvent::ItemUpsert {
            chat_id: "chat-1".into(),
            item: Item::Tool {
                id: "t".into(),
                name: String::new(),
                summary: String::new(),
                status,
                call: std::sync::Arc::new(aurora_chat_model::ToolCall {
                    tool: "present_artifact".into(),
                    args: args.into(),
                    result: Some(result.into()),
                    ..Default::default()
                }),
            },
        };
        let first = r#"{"success":true,"artifactId":"plan","title":"The plan","kind":"markdown","versionTag":"v1"}"#;
        let tab = just_made(&made(ToolStatus::Done, r#"{"artifactId":"plan"}"#, first)).expect("a tab");
        assert_eq!((tab.kind, tab.key.as_str(), tab.title.as_str()), (Kind::Artifact, "plan", "The plan"));
        assert_eq!(tab.parent.as_deref(), Some("chat-1"));
        // Not while it is written, not inside the reply, not for a later version.
        assert!(just_made(&made(ToolStatus::Running, "{}", first)).is_none());
        assert!(just_made(&made(ToolStatus::Done, r#"{"artifactPlacement":"inline"}"#, first)).is_none());
        assert!(just_made(&made(ToolStatus::Done, "{}", &first.replace("v1", "v2"))).is_none());
        assert!(just_made(&made(ToolStatus::Done, "{}", "[error] no")).is_none());
    }

    #[test]
    fn a_document_of_another_chat_does_not_stay_in_view() {
        let tabs = [
            (1, Kind::Files, None),
            (2, Kind::Canvas, None),
            (3, Kind::Artifact, Some("a".to_string())),
        ];
        assert_eq!(leave_document(&tabs, Some(3), "a"), None);
        assert_eq!(leave_document(&tabs, Some(3), "b"), Some(Some(2)));
        assert_eq!(leave_document(&tabs, Some(1), "b"), None);
        assert_eq!(leave_document(&tabs[2..], Some(3), "b"), Some(None));
    }
}
