use gpui_kit::TestAppContext;
use serde_json::json;

use super::{open, server, ROOT};

#[gpui_kit::test]
fn a_server_is_switched_off_and_the_project_is_sent(cx: &mut TestAppContext) {
    let mut page = open(vec![server("notes", "connected", json!({}))], cx);
    assert_eq!(page.calls("mcp_set_workspace")[0]["root"], ROOT);
    page.click(("enable", 0usize));
    assert_eq!(
        page.calls("mcp_toggle_server"),
        vec![json!({ "id": "notes", "enabled": false })]
    );
    assert_eq!(page.db.lock().unwrap().servers[0]["config"]["enabled"], false);
}

#[gpui_kit::test]
fn a_refused_change_says_why_beside_the_server(cx: &mut TestAppContext) {
    let mut page = open(vec![server("notes", "disconnected", json!({}))], cx);
    page.host
        .fail("mcp_connect_server", "This window cannot change anything yet.");
    page.click("connect");
    let failure = page
        .page
        .read_with(page.cx, |page, _| page.mcp.failures["notes"].clone());
    assert_eq!(
        failure,
        "Could not connect this server: This window cannot change anything yet."
    );
}

#[gpui_kit::test]
fn pushed_servers_show_without_asking(cx: &mut TestAppContext) {
    let mut page = open(Vec::new(), cx);
    assert!(!page.shown(("open", 0usize)));
    page.host
        .emit("mcp_servers_changed", json!([server("late", "connected", json!({}))]));
    page.cx.run_until_parked();
    assert!(page.shown(("open", 0usize)));
}

#[gpui_kit::test]
fn removing_a_server_asks_first(cx: &mut TestAppContext) {
    let mut page = open(vec![server("notes", "connected", json!({}))], cx);
    page.click(("open", 0usize));
    page.click("remove");
    assert!(page.calls("mcp_remove_server").is_empty());
    page.click("confirm-action");
    assert_eq!(page.calls("mcp_remove_server"), vec![json!({ "id": "notes" })]);
    assert!(!page.shown("remove"));
}

#[gpui_kit::test]
fn a_directory_server_is_added_through_the_form(cx: &mut TestAppContext) {
    let mut page = open(Vec::new(), cx);
    // Playwright is the second entry and needs nothing filled in.
    page.click(("add-entry", 1usize));
    page.click("editor-save");
    let added = page.calls("mcp_add_server");
    assert_eq!(added.len(), 1);
    let config = &added[0]["config"];
    assert_eq!(config["name"], "playwright");
    assert_eq!(config["id"], "playwright");
    assert_eq!(config["args"], json!(["-y", "@playwright/mcp@latest"]));
    assert_eq!(config["scope"], "global");
    assert_eq!(config["autoApprove"], true);
    // The new server's own page opens.
    assert!(page.shown("remove"));
}

#[gpui_kit::test]
fn choosing_a_server_leaves_an_edit(cx: &mut TestAppContext) {
    let mut page = open(vec![server("notes", "connected", json!({}))], cx);
    page.click(("open", 0usize));
    page.click("edit");
    assert!(page.shown("editor-save"));
    page.click(("open", 0usize));
    assert!(!page.shown("editor-save"));
    assert!(page.shown("remove"));
}

#[gpui_kit::test]
fn editing_a_server_saves_its_keys_untouched(cx: &mut TestAppContext) {
    let env = json!({ "env": { "API_KEY": "made-up-key-456" } });
    let mut page = open(vec![server("notes", "connected", env)], cx);
    page.click(("open", 0usize));
    page.click("edit");
    page.click("editor-save");
    let saved = page.calls("mcp_update_server");
    assert_eq!(saved[0]["config"]["env"]["API_KEY"], "made-up-key-456");
}

/// Alvan, 2026-12-28: sixteen servers were listed twice and had to be opened.
#[gpui_kit::test]
fn what_is_on_stands_first_and_one_is_always_shown(cx: &mut TestAppContext) {
    let off = json!({ "enabled": false });
    let servers = vec![
        server("a-off", "disconnected", off.clone()),
        server("b-on", "connected", json!({})),
        server("c-off", "disconnected", off),
    ];
    let mut page = open(servers, cx);
    let current = |page: &super::Fixture<'_>| {
        page.page.read_with(page.cx, |p, _| p.mcp.current().map(|s| s.config.id.clone()))
    };
    assert_eq!(current(&page).as_deref(), Some("b-on"));
    page.click(("open", 1usize));
    assert_eq!(current(&page).as_deref(), Some("a-off"), "what is off comes after");
    // Turned on, it stays where the pointer is until the page is shown again.
    page.click(("enable", 1usize));
    assert_eq!(page.calls("mcp_toggle_server"), vec![json!({ "id": "a-off", "enabled": true })]);
    page.click(("open", 2usize));
    assert_eq!(current(&page).as_deref(), Some("c-off"));
    page.cx.update(|_, cx| page.page.update(cx, |p, cx| p.show(crate::Tab::Mcp, cx)));
    page.click(("open", 0usize));
    assert_eq!(current(&page).as_deref(), Some("a-off"), "now among those that are on");
}
