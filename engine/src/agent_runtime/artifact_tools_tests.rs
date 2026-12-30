use super::*;

fn store() -> (tempfile::TempDir, SessionStore) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = SessionStore::new_folder(dir.path().to_path_buf());
    store.ensure_thread("chat-1", None, None).expect("thread");
    (dir, store)
}

fn said(result: Result<String, String>) -> Value {
    serde_json::from_str(&result.expect("a result")).expect("json")
}

#[test]
fn a_document_is_saved_patched_and_read_back_as_the_desktop_app_answers() {
    let (_dir, store) = store();
    let first = present(
        &store,
        "chat-1",
        &json!({ "artifactId": "plan", "artifactTitle": " The plan ", "artifactKind": "markdown",
            "content": "# Plan\none\ntwo\nthree" }),
    );
    assert_eq!(
        first.expect("saved"),
        r#"{"success":true,"artifactId":"plan","title":"The plan","kind":"markdown","versionTag":"v1","message":"Presented The plan (v1) in Canvas"}"#
    );
    let second = said(present(
        &store,
        "chat-1",
        &json!({ "artifactId": "plan", "title": "The plan", "kind": "markdown",
            "baseVersionTag": "v1", "patches": [{ "find": "two", "replace": "2" }] }),
    ));
    assert_eq!(second["versionTag"], "v2");

    let list = said(read(&store, "chat-1", &json!({})));
    assert_eq!(list["artifacts"][0]["latestVersionTag"], "v2");
    assert_eq!(list["artifacts"][0]["kind"], "markdown");
    let whole = said(read(&store, "chat-1", &json!({ "artifactId": "plan", "versionTag": "v1" })));
    assert_eq!(whole["content"], "# Plan\none\ntwo\nthree");
    let found = said(read(
        &store,
        "chat-1",
        &json!({ "artifactId": "plan", "query": "one", "contextLines": "1" }),
    ));
    assert_eq!(found["excerpts"], json!([{ "startLine": 1, "endLine": 3, "content": "# Plan\none\n2" }]));
}

#[test]
fn what_needs_a_web_engine_is_refused_and_nothing_is_saved() {
    let (_dir, store) = store();
    for kind in ["react", "mermaid"] {
        let refused = present(
            &store,
            "chat-1",
            &json!({ "artifactId": "x", "artifactTitle": "X", "artifactKind": kind, "content": "graph TD" }),
        )
        .expect_err("refused");
        assert!(refused.contains("nothing was saved") && refused.contains("aurora-ui"), "{refused}");
    }
    let list = said(read(&store, "chat-1", &json!({})));
    assert_eq!(list["artifacts"], json!([]));
}

/// The tool list is the start of the cached request: one byte changed for this
/// window and a conversation that moves here is paid for from its beginning.
#[test]
fn the_window_changes_no_byte_of_the_tool_list() {
    let shared: Value =
        serde_json::from_str(include_str!("turn_build/tools/present_artifact.json")).expect("json");
    let tool = AllowedTool {
        name: PRESENT.into(),
        description: shared["function"]["description"].as_str().expect("words").into(),
        parameters: shared["function"]["parameters"].clone(),
    };
    let (_dir, store) = store();
    let store = Arc::new(store);
    let registry = ToolRegistry::default();
    registry.register(Arc::new(ArtifactTool { tool: tool.clone(), store: store.clone() }));
    registry.register(Arc::new(crate::tools::canvas::CanvasGuidelinesTool));
    let list = |registry: &ToolRegistry| {
        [PRESENT, "canvas_guidelines"].map(|name| {
            let schema = registry.get(name).expect("listed").schema();
            (schema.name, schema.description, schema.input_schema.to_string())
        })
    };
    let before = list(&registry);
    run_in_engine(&registry, &[tool], &store);
    assert_eq!(list(&registry), before);
}

#[test]
fn a_page_of_parts_alone_is_put_in_its_fence() {
    let parts = "root = Page([a])\na = Text(\"Hello\")";
    assert_eq!(in_its_fence(format!("\n{parts}\n")), format!("```aurora-ui\n{parts}\n```\n"));
    for kept in ["# Root\nroot = Page([a])", "root cause = Page", "root = Page([a])\n```rust\n```"] {
        assert_eq!(in_its_fence(kept.into()), kept);
    }
}

/// Draws nothing: says what it was asked, as a picture one pixel wide per CSS pixel.
struct MadeUpCamera;

#[async_trait]
impl CanvasCamera for MadeUpCamera {
    async fn photograph(
        &self,
        source: &str,
        svg: bool,
        width: u32,
    ) -> Result<Vec<(Option<String>, canvas_picture::CanvasCapture)>, String> {
        if source.contains("broken") {
            return Err("it reported no size".into());
        }
        let height = if svg { 200 } else { 300 };
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(width, height)
            .write_to(&mut png, image::ImageFormat::Png)
            .map_err(|error| error.to_string())?;
        Ok(vec![(None, canvas_picture::CanvasCapture {
            png: png.into_inner(),
            content_height: height,
            drawn_height: height,
            runtime_error: None,
            height_guessed: false,
        })])
    }

    fn problems(&self, markdown: &str) -> Vec<String> {
        markdown.lines().filter(|line| line.contains("wrong")).map(str::to_owned).collect()
    }
}

/// Reported by an agent on 2026-12-30: the tool was offered and answered that the
/// conversation had to be opened in the desktop app, about a canvas just made in it.
#[tokio::test]
async fn a_canvas_is_photographed_without_being_open() {
    let (_dir, store) = store();
    let store = Arc::new(store);
    let make = |id: &str, kind: &str, content: &str| {
        let made = json!({ "artifactId": id, "artifactTitle": id, "artifactKind": kind, "content": content });
        present(&store, "chat-1", &made).expect("saved");
    };
    make("page", "html", "<h1>hi</h1>");
    make("bad", "html", "broken");
    make("notes", "markdown", "# Notes\nthis is wrong");
    let ask = |input: Value| {
        let store = store.clone();
        async move { look(&store, "chat-1", &input, Some(&MadeUpCamera)).await }
    };

    let seen = ask(json!({ "artifactId": "page", "width": 390 })).await.expect("a picture");
    assert!(seen.starts_with("<aurora_image ") && seen.contains("drawn at 390px wide (300px tall)"), "{}", &seen[seen.len() - 200..]);
    let usual = ask(json!({ "artifactId": "page" })).await.expect("a picture");
    assert!(usual.contains("drawn at 900px wide"));
    let text = ask(json!({ "artifactId": "notes" })).await.expect("words");
    assert!(text.contains("is a text document") && text.contains("- this is wrong"), "{text}");
    assert!(!text.contains("aurora_image"));

    let failed = ask(json!({ "artifactId": "bad" })).await.expect_err("said");
    assert!(failed.contains("“bad” v1 was not photographed: it reported no size"), "{failed}");
    let gone = ask(json!({ "artifactId": "gone" })).await.expect_err("said");
    assert!(gone.starts_with("canvas_screenshot: artifact 'gone' does not exist"), "{gone}");
    let blind = look(&store, "chat-1", &json!({ "artifactId": "page" }), None).await.expect_err("said");
    assert!(blind.contains("cannot draw a canvas") && !blind.contains("desktop app"), "{blind}");
}

#[test]
fn wrong_calls_say_what_today_says() {
    let (_dir, store) = store();
    let ask = |input: Value| present(&store, "chat-1", &input).expect_err("refused");
    assert!(ask(json!({ "artifactId": "a" })).contains("are required"));
    let head = json!({ "artifactId": "a", "artifactTitle": "A", "artifactKind": "html" });
    let with = |key: &str, value: Value| {
        let mut call = head.clone();
        call[key] = value;
        call
    };
    assert!(ask(head.clone()).contains("but not both"));
    assert_eq!(ask(with("content", json!("  "))), "present_artifact: content cannot be empty");
    assert_eq!(ask(with("patches", json!({}))), "present_artifact: patches must be an array");
    assert_eq!(ask(with("patches", json!([{ "replace": "" }]))), "present_artifact: patches[0].find is required");
    let missing = read(&store, "chat-1", &json!({ "artifactId": "gone" })).expect_err("refused");
    assert!(missing.contains("has no artifacts yet"), "{missing}");
    assert!(read(&store, "chat-1", &json!({ "contextLines": 21 })).is_err());
}
