//! Project discovery end-to-end against a real isolated `EngineLink`:
//! - projects with long folder names (>120 chars, hash-truncated slugs)
//! - projects whose only chats are archived
//! - empty projects remembered in `agent_last_workspace`

use std::path::{Path, PathBuf};

use aurora_engine_link::EngineLink;
use aurora_host::Host;
use serde_json::json;

fn write_chat(data: &Path, project_dir: &Path, root: &str, id: &str, title: &str, archived: Option<&str>) {
    let _ = std::fs::create_dir_all(project_dir.join(id));
    std::fs::write(
        project_dir.join("project.json"),
        json!({
            "workspaceRoot": root,
            "createdAt": "2026-12-01T00:00:00Z",
            "lastOpenedAt": "2026-12-01T00:00:00Z"
        })
        .to_string(),
    )
    .expect("project.json");
    let line = json!({
        "event_id": format!("e-{id}"),
        "role": "user",
        "blocks": [{"type": "text", "text": title}],
        "timestamp": 1_798_000_000_000i64
    })
    .to_string();
    let thread = project_dir.join(id);
    std::fs::write(thread.join("conversation.jsonl"), format!("{line}\n")).expect("jsonl");
    let mut meta = json!({
        "threadId": id,
        "workspaceRoot": root,
        "title": title,
        "createdAt": "2026-12-01T00:00:00Z",
        "updatedAt": "2026-12-02T00:00:00Z"
    });
    if let Some(at) = archived {
        meta["archivedAt"] = json!(at);
    }
    std::fs::write(thread.join("meta.json"), meta.to_string()).expect("meta.json");
    let _ = data;
}

#[tokio::test]
async fn projects_discover_long_names_archived_only_and_empty_last_workspace() {
    let root = std::env::temp_dir().join(format!(
        "aurora-engine-projects-{}",
        uuid::Uuid::new_v4()
    ));
    let data = root.join("data");
    std::fs::create_dir_all(&data).expect("data dir");
    std::env::set_var("AURORA_DATA_ROOT", &data);

    let (link, _events) = EngineLink::start().expect("engine starts");

    // 1. Long project folder name (>120 chars -> hash-truncated slug).
    let long_root = root
        .join("work")
        .join("project-00-with-a-very-long-folder-name-that-exceeds-the-one-hundred-twenty-character-slug-limit-on-windows")
        .to_string_lossy()
        .into_owned();
    assert!(long_root.len() > 120, "test path must exceed 120 chars: {}", long_root.len());

    // Create the project folder through the real engine via thread_create so slug matches.
    let created = link
        .call(
            "thread_create",
            json!({
                "workspaceRoot": long_root,
                "title": "Long project chat"
            }),
        )
        .await
        .expect("thread_create long");
    let long_id = created
        .as_str()
        .or_else(|| created["id"].as_str())
        .or_else(|| created["threadId"].as_str())
        .expect("thread_create returned id")
        .to_string();

    // Write one message into that thread's conversation.jsonl so message_count > 0.
    let folder = link
        .call("thread_folder", json!({ "threadId": long_id }))
        .await
        .expect("thread_folder");
    let thread_dir = PathBuf::from(folder.as_str().expect("folder string"));
    let project_dir = thread_dir.parent().expect("project dir");
    write_chat(
        &data,
        project_dir,
        &long_root,
        &long_id,
        "Long project chat",
        None,
    );

    // 2. Archived-only project.
    let archived_root = root.join("work").join("archived-only").to_string_lossy().into_owned();
    let created_archived = link
        .call(
            "thread_create",
            json!({
                "workspaceRoot": archived_root,
                "title": "Archived chat"
            }),
        )
        .await
        .expect("thread_create archived");
    let archived_id = created_archived
        .as_str()
        .or_else(|| created_archived["id"].as_str())
        .or_else(|| created_archived["threadId"].as_str())
        .expect("thread_create archived id")
        .to_string();
    let archived_folder = link
        .call("thread_folder", json!({ "threadId": archived_id }))
        .await
        .expect("archived thread_folder");
    let archived_dir = PathBuf::from(archived_folder.as_str().expect("folder string"));
    let archived_at = chrono::Utc::now().to_rfc3339();
    write_chat(
        &data,
        archived_dir.parent().expect("project dir"),
        &archived_root,
        &archived_id,
        "Archived chat",
        Some(&archived_at),
    );

    // 3. Empty project saved as `agent_last_workspace`.
    let empty_root = root.join("work").join("empty-last").to_string_lossy().into_owned();
    link.call(
        "set_setting",
        json!({ "key": "agent_last_workspace", "value": empty_root }),
    )
    .await
    .expect("set_setting");

    let projects = link.projects().await.expect("projects");
    let roots: Vec<&str> = projects.iter().map(|p| p.root.as_str()).collect();
    assert_eq!(roots, vec![long_root.as_str(), archived_root.as_str(), empty_root.as_str()]);

    let long_chats = link.chats(&long_root).await.expect("chats for long project");
    assert_eq!(long_chats.len(), 1);
    assert_eq!(long_chats[0].title, "Long project chat");

    let archived_chats = link.chats(&archived_root).await.expect("chats for archived-only");
    assert!(archived_chats.is_empty());

    let _ = std::fs::remove_dir_all(&root);
}
