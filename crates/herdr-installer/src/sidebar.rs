//! Add the menu to copies of Herdr's installed lists, preserving their sorting, pins and navigation.

use std::{collections::BTreeSet, fs, path::Path};

use serde_json::Value;

use super::{Files, Result};

pub const LISTS: [&str; 2] = ["agents", "sheet-side"];

pub fn connect(node: &mut Value, lists: &mut BTreeSet<&'static str>) {
    if let Some(content) = node.get_mut("content") {
        let list = match content["mod"].as_str() {
            Some("agents") => Some("agents"),
            Some("sheet-side") if content["props"]["part"] == "agents" => Some("sheet-side"),
            _ => None,
        };
        if let Some(list) = list {
            lists.insert(list);
            content["mod"] = format!("gitui-{list}").into();
        }
    }
    if let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) {
        for child in children {
            connect(child, lists);
        }
    }
}

pub fn files(mods: &Path, list: &str) -> Result<Files> {
    let source = mods.join(list);
    let mut files = Files::new();
    for entry in fs::read_dir(&source).map_err(|e| format!("{}: {e}", source.display()))? {
        let entry = entry?;
        let name = entry.file_name().into_string().map_err(|_| "invalid module filename")?;
        if entry.file_type()?.is_file() && (name == "mod.json" || name.ends_with(".js")) {
            files.insert(name, fs::read(entry.path())?);
        }
    }
    if !files.contains_key("mod.json") || !files.contains_key("main.js") {
        return Err(format!("Incomplete Herdr module: {}", source.display()).into());
    }
    let script = if list == "agents" { "main.js" } else { "agents.js" };
    let rows = files.get(script).ok_or("Missing Herdr agent list")?;
    let patched = add_menu(std::str::from_utf8(rows)?)?;
    files.insert(script.into(), patched.into_bytes());
    files.insert("gitui-address.js".into(), include_bytes!("../../../herdr/address.js").to_vec());
    Ok(files)
}

// Match only row IDs, including rail and helper rows, never headers, icons or pin buttons.
fn add_menu(source: &str) -> Result<String> {
    let mut patched = source.to_owned();
    for (id, address) in [
        ("ag-${a.address}", "a.address"),
        ("agent-${a.address}", "a.address"),
        ("sub-${k.address}", "k.address"),
        ("helper-${parent}-${k.address}", "k.address"),
    ] {
        let row = format!(".id(`{id}`)");
        let with_menu = format!(r#"{row}.on_mouse_down("right", addressMenu({address}))"#);
        patched = patched.replace(&row, &with_menu);
    }
    if patched == source {
        return Err("Unsupported Herdr agent list: no known session rows".into());
    }
    Ok(format!("import {{ addressMenu }} from \"./gitui-address.js\";\n{patched}"))
}
