//! Compose the GitUI controls without changing Herdr's tab or Changes modules.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::{Result, sidebar};

pub fn launcher(node: &Value) -> Option<&str> {
    if node["content"]["mod"] == "gitui" {
        return node["content"]["props"]["gitui"].as_str();
    }
    node["children"].as_array()?.iter().find_map(launcher)
}

pub fn configure(
    layout: &mut Value,
    button: &Value,
    existing: Option<&Value>,
) -> Result<BTreeSet<&'static str>> {
    let mut changes = false;
    add_changes_button(layout, button, &mut changes)?;

    // Migrate only exact copies of earlier layouts, never a user's edits.
    let mut managed = changes && existing == Some(layout);
    let mut lists = BTreeSet::new();
    sidebar::connect(layout, &mut lists);
    managed |= changes && existing == Some(layout);

    let tabs = add_bar_button(layout, button, Bar::Tabs);
    managed |= tabs && existing == Some(layout);
    let status = add_bar_button(layout, button, Bar::Status);
    // Older k-tabs layouts could already have a status button, but no toolbar.
    managed |= !tabs && status && existing == Some(layout);
    let tabs = tabs || add_bar_button(layout, button, Bar::KTabs);
    if !tabs && !status && !changes {
        return Err("Select a Herdr layout with tabs, a status bar or Changes and retry.".into());
    }
    if !managed && existing.is_some_and(|old| old != layout) {
        return Err("GitUI layout already exists; refusing to overwrite local edits".into());
    }
    Ok(lists)
}

#[derive(Clone, Copy)]
enum Bar {
    Tabs,
    Status,
    KTabs,
}

fn add_bar_button(node: &mut Value, button: &Value, bar: Bar) -> bool {
    let kind = node["content"]["mod"].as_str();
    let row = node["type"] == "row";
    let (id, style) = match (bar, kind) {
        (
            Bar::Tabs,
            Some(style @ ("tabs" | "sheet-tabs" | "tabs-graph" | "terminals-bar" | "zed-tabs")),
        )
        | (Bar::KTabs, Some(style @ "k-tabs")) => {
            let style = json!(if style == "k-tabs" { "tabs" } else { style });
            wrap_bar(node, "gitui-tabs");
            ("gitui-toolbar", style)
        }
        (Bar::Tabs, _) if row && node["id"] == "tabs" => ("gitui-toolbar", json!("zed-tabs")),
        (Bar::Status, _) if is_status_bar(node, kind) => {
            if !row {
                wrap_bar(node, "gitui-status-content");
            }
            ("gitui-status", json!("status"))
        }
        _ => {
            return node.get_mut("children").and_then(Value::as_array_mut).is_some_and(
                |children| children.iter_mut().any(|child| add_bar_button(child, button, bar)),
            );
        }
    };

    let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) else {
        return false;
    };
    let mut content = button.clone();
    content["props"]["toolbar"] = style;
    children.push(json!({
        "id": id, "type": "block", "size": {"px": 68}, "content": content
    }));
    true
}

fn is_status_bar(node: &Value, kind: Option<&str>) -> bool {
    let status = matches!(node["id"].as_str(), Some("status" | "status-bar" | "statusbar"));
    match node["type"].as_str() {
        Some("row") => status,
        Some("block") => kind.is_some() && (status || kind == Some("workspace-status")),
        _ => false,
    }
}

// Keep the bar's id, height, drag region and visibility on the outer row.
fn wrap_bar(node: &mut Value, id: &str) {
    let mut content = node.as_object_mut().unwrap().shift_remove("content").unwrap();
    // Older tabs-graph copies draw their own button when given a launcher.
    if content["mod"] == "tabs-graph"
        && let Some(props) = content.get_mut("props").and_then(Value::as_object_mut)
    {
        props.shift_remove("gitui");
    }
    node["type"] = json!("row");
    node["resizable"] = json!(false);
    node["children"] = json!([{"id": id, "type": "block", "content": content}]);
}

fn add_changes_button(node: &mut Value, button: &Value, found: &mut bool) -> Result<()> {
    let node = node.as_object_mut().ok_or("layout node must be an object")?;
    if matches!(
        node.get("id").and_then(Value::as_str),
        Some(
            "gitui-button"
                | "gitui-changes"
                | "gitui-toolbar"
                | "gitui-tabs"
                | "gitui-status"
                | "gitui-status-content"
        )
    ) {
        return Err("layout already contains GitUI blocks".into());
    }
    let kind = node.get("content").and_then(|content| content["mod"].as_str());
    let is_changes = matches!(kind, Some("changes" | "zed-changes"));
    if let Some(children) = node.get_mut("children") {
        let children = children.as_array_mut().ok_or("layout children must be an array")?;
        if is_changes && !children.is_empty() {
            return Err("Changes panel unexpectedly has children".into());
        }
        for child in children {
            add_changes_button(child, button, found)?;
        }
    }
    if is_changes {
        if *found {
            return Err("expected exactly one Changes panel".into());
        }
        *found = true;
        let content = node.shift_remove("content").unwrap();
        // Keep the outer id so the existing Changes toggle still selects this panel.
        node.insert("type".into(), json!("column"));
        node.insert("resizable".into(), json!(false));
        node.insert(
            "children".into(),
            json!([
                {"id": "gitui-button", "type": "block", "size": {"px": 32}, "content": button},
                {"id": "gitui-changes", "type": "block", "content": content},
            ]),
        );
    }
    Ok(())
}
