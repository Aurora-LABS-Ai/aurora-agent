//! Finding things by role and name in every frame of a page, frames from other
//! sites included, and saying where on screen they are.
use super::super::pages::mask;
use crate::engine::Page;
use aurora_lib::native::ToolError;
use serde_json::{json, Value};

pub(super) struct Found {
    pub role: String,
    pub name: String,
    pub node: i64,
    /// The frame's address.
    pub frame: String,
    /// Set for a frame from another site, which is spoken to on its own.
    pub session: Option<String>,
}

fn failed(error: String) -> ToolError {
    ToolError::Execution(error)
}

/// One DevTools call to the page, or to the frame with this session.
pub(super) async fn send(page: &Page, session: Option<&str>, method: &str, params: Value) -> Result<Value, String> {
    match session {
        Some(session) => page.devtools_in(session, method, params).await,
        None => page.devtools(method, params).await,
    }
}

fn frames(tree: &Value, out: &mut Vec<(String, String)>) {
    let frame = &tree["frame"];
    if let Some(id) = frame["id"].as_str() {
        out.push((id.into(), frame["url"].as_str().unwrap_or_default().into()));
    }
    for child in tree["childFrames"].as_array().into_iter().flatten() {
        frames(child, out);
    }
}

/// Every accessibility tree of the page: (frame address, session, tree).
async fn trees(page: &Page, only: Option<&str>) -> Result<Vec<(String, Option<String>, Value)>, ToolError> {
    let wanted = |address: &str| only.is_none_or(|part| address.contains(part));
    let tree = page.devtools("Page.getFrameTree", json!({})).await.map_err(failed)?;
    let mut here = Vec::new();
    frames(&tree["frameTree"], &mut here);
    let mut trees = Vec::new();
    for (id, address) in here.into_iter().filter(|(_, a)| wanted(a)) {
        // A frame from another site refuses here and is asked below.
        if let Ok(tree) = page.devtools("Accessibility.getFullAXTree", json!({ "frameId": id })).await {
            trees.push((address, None, tree));
        }
    }
    for frame in page.frames() {
        // A frame that has gone since it was listed answers with an error.
        let Ok(own) = page.devtools_in(&frame.session, "Page.getFrameTree", json!({})).await else { continue };
        let address = own["frameTree"]["frame"]["url"].as_str().unwrap_or_default().to_owned();
        if !wanted(&address) {
            continue;
        }
        if let Ok(tree) = page.devtools_in(&frame.session, "Accessibility.getFullAXTree", json!({})).await {
            trees.push((address, Some(frame.session), tree));
        }
    }
    for (_, _, tree) in &mut trees {
        mask(page, tree).await.map_err(failed)?;
    }
    Ok(trees)
}

/// Everything with a role, in every frame whose address holds `frame`.
pub(super) async fn find(page: &Page, role: Option<&str>, name: Option<&str>, frame: Option<&str>) -> Result<Vec<Found>, ToolError> {
    let wanted = name.map(str::to_lowercase);
    let mut found = Vec::new();
    for (address, session, tree) in trees(page, frame).await? {
        for node in tree["nodes"].as_array().into_iter().flatten() {
            let kind = node["role"]["value"].as_str().unwrap_or_default();
            let words = node["name"]["value"].as_str().unwrap_or_default();
            let Some(dom) = node["backendDOMNodeId"].as_i64() else { continue };
            if node["ignored"] == true || matches!(kind, "InlineTextBox" | "RootWebArea" | "none" | "generic") {
                continue;
            }
            let role_ok = match role {
                Some(role) => kind.eq_ignore_ascii_case(role),
                // Without a role, text nodes only repeat their parents.
                None => kind != "StaticText",
            };
            if role_ok && wanted.as_ref().is_none_or(|w| words.to_lowercase().contains(w)) {
                found.push(Found { role: kind.into(), name: words.into(), node: dom, frame: address.clone(), session: session.clone() });
            }
        }
    }
    // An exact name wins over one that merely contains it.
    if let Some(wanted) = &wanted {
        if found.iter().any(|f| f.name.to_lowercase() == *wanted) {
            found.retain(|f| f.name.to_lowercase() == *wanted);
        }
    }
    Ok(found)
}

/// The corners of an element, in its own frame's view.
async fn quad(page: &Page, session: Option<&str>, node: i64) -> Result<[f64; 8], ToolError> {
    let model = send(page, session, "DOM.getBoxModel", json!({ "backendNodeId": node }))
        .await
        .map_err(|e| failed(format!("it is not on screen: {e}")))?;
    let corners: Vec<f64> = model["model"]["content"].as_array().into_iter().flatten().filter_map(Value::as_f64).collect();
    corners.try_into().map_err(|_| failed("it has no size on screen".into()))
}

/// Where its middle is in the page's view, scrolled into it first.
pub(super) async fn middle(page: &Page, found: &Found) -> Result<(i32, i32), ToolError> {
    let session = found.session.as_deref();
    let _ = send(page, session, "DOM.scrollIntoViewIfNeeded", json!({ "backendNodeId": found.node })).await;
    let q = quad(page, session, found.node).await?;
    let (mut x, mut y) = ((q[0] + q[2] + q[4] + q[6]) / 4., (q[1] + q[3] + q[5] + q[7]) / 4.);
    // A frame from another site counts from its own corner: add where each
    // frame on the way up sits in the one holding it.
    let attached = page.frames();
    let mut inside = found.session.clone();
    while let Some(session) = inside {
        let frame = attached.iter().find(|f| f.session == session).ok_or_else(|| failed("its frame has gone".into()))?;
        let parent = frame.parent.as_deref();
        let owner = send(page, parent, "DOM.getFrameOwner", json!({ "frameId": frame.target })).await.map_err(failed)?;
        let owner = owner["backendNodeId"].as_i64().ok_or_else(|| failed("its frame has no place in the page".into()))?;
        let corner = quad(page, parent, owner).await?;
        x += corner[0];
        y += corner[1];
        inside = frame.parent.clone();
    }
    Ok((x as i32, y as i32))
}
