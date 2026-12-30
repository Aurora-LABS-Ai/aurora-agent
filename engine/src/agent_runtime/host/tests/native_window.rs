//! The native window's turns are built by the engine (`no_window`), yet a
//! person is in front of it: its questions and approval requests must reach
//! it, and the terminal's and the browser's must still be refused at once.

use super::*;
use crate::agent_runtime::host::NATIVE_WINDOW_CLIENT;
use crate::tools::permissions::{
    PermissionEmitter, PermissionRequestPayload, PermissionRouter, TauriPermitter,
};

#[derive(Default)]
struct Asked(StdMutex<Vec<String>>);

impl PermissionEmitter for Asked {
    fn emit_permission_request(&self, payload: &PermissionRequestPayload) {
        self.0.lock().expect("asked mutex").push(payload.turn_id.clone());
    }
}

struct Run {
    /// What the tool's result told the model.
    result: String,
    asked: usize,
    file_is_there: bool,
    questions_shown: usize,
}

/// One full turn from a scripted model that calls `tool`, sent as `client`.
/// `allow`: what the person answers if asked.
async fn run(client: &str, tool: &str, allow: bool) -> Run {
    let project = tempfile::tempdir().expect("project");
    let file = project.path().join("doomed.txt");
    std::fs::write(&file, "x").expect("write");
    let input = if tool == "ask_question" {
        serde_json::json!({"questions": [{"id": "q", "prompt": "Which?", "options": [{"id": "a", "label": "A"}]}]})
    } else if tool == "present_artifact" {
        serde_json::json!({"artifactId": "note", "artifactTitle": "Note", "artifactKind": "markdown", "content": "# Note"})
    } else {
        serde_json::json!({"path": file.to_string_lossy()})
    };
    let api = Arc::new(MockApi::new(vec![
        TurnScript::Reply {
            events: vec![],
            result: Ok(turn_usage(assistant_tool_use_msg("call-1", tool, input), "tool_use")),
        },
        TurnScript::Reply {
            events: vec![],
            result: Ok(turn_usage(assistant_text_msg("done"), "end_turn")),
        },
    ]));
    let dir = tempfile::tempdir().expect("tempdir");
    let registry = Arc::new(AgentRegistry::new(
        Arc::new(MockApiFactory::from_api(api)),
        dir.path().to_path_buf(),
    ));
    crate::tools::register_builtin_tools(
        &registry.tools(),
        Arc::new(crate::tools::shell_editor_todo::NoopIdeEventSink),
        None,
    );
    let router = Arc::new(PermissionRouter::new());
    let asked = Arc::new(Asked::default());
    crate::tools::install_permission_gate(
        &registry.tools(),
        Arc::new(TauriPermitter::new(router.clone(), asked.clone())),
    );
    let emitter = Arc::new(MockEmitter::default());

    let turn_id = format!("turn-{client}-{tool}-{allow}");
    let mut request = make_request(&turn_id, "thread-native", "go");
    request.no_window = true;
    request.client = Some(client.to_string());
    request.workspace_path = Some(project.path().to_string_lossy().into_owned());
    request.tools = vec![allowed_tool(tool)];
    let driver = TurnDriver::new(registry.clone(), emitter.clone());
    let task = tokio::spawn(async move { driver.run_turn(request).await });

    let mut answered = false;
    while !task.is_finished() {
        if !answered && !asked.0.lock().expect("asked mutex").is_empty() {
            router.resolve(&turn_id, tool, allow).expect("the request is waiting");
            answered = true;
        }
        if !answered && !emitter.snapshot_tool_pendings().is_empty() {
            registry
                .post_tool_result(&turn_id, "call-1", "the person's answer".into(), false)
                .expect("the question is waiting");
            answered = true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let summary = task.await.expect("join").expect("turn");
    let result = match &summary.tool_results[0].blocks[0] {
        ContentBlock::ToolResult { content, .. } => content.clone(),
        other => panic!("expected a tool result, got {other:?}"),
    };
    let asked = asked.0.lock().expect("asked mutex").len();
    Run {
        result,
        asked,
        file_is_there: file.exists(),
        questions_shown: emitter.snapshot_tool_pendings().len(),
    }
}

#[tokio::test]
async fn the_native_window_is_asked_and_allow_runs_the_tool() {
    let run = run(NATIVE_WINDOW_CLIENT, "delete_path", true).await;
    assert_eq!(run.asked, 1, "{}", run.result);
    assert!(!run.file_is_there, "allowed, so the file is gone: {}", run.result);
}

#[tokio::test]
async fn refusing_keeps_the_tool_from_running() {
    let run = run(NATIVE_WINDOW_CLIENT, "delete_path", false).await;
    assert_eq!(run.asked, 1, "{}", run.result);
    assert!(run.file_is_there, "refused: {}", run.result);
}

#[tokio::test]
async fn the_terminal_and_the_browser_are_refused_with_nothing_sent() {
    for client in ["terminal", "web"] {
        let run = run(client, "delete_path", true).await;
        assert_eq!(run.asked, 0, "{client}");
        assert!(run.file_is_there, "{client}: {}", run.result);
    }
}

#[tokio::test]
async fn the_engine_makes_the_native_windows_documents_and_no_others() {
    let made = run(NATIVE_WINDOW_CLIENT, "present_artifact", true).await;
    assert!(made.result.contains(r#""message":"Presented Note (v1) in Canvas""#), "{}", made.result);
    assert_eq!(made.asked, 0);
    let refused = run("terminal", "present_artifact", true).await;
    assert!(refused.result.contains("Artifacts open only"), "{}", refused.result);
}

#[tokio::test]
async fn a_question_reaches_the_native_window_and_no_other() {
    let shown = run(NATIVE_WINDOW_CLIENT, "ask_question", true).await;
    assert_eq!(shown.questions_shown, 1);
    assert_eq!(shown.result, "the person's answer");
    for client in ["terminal", "web"] {
        let run = run(client, "ask_question", true).await;
        assert_eq!(run.questions_shown, 0, "{client}");
        assert!(run.result.contains("Question cards show only"), "{client}: {}", run.result);
    }
}
