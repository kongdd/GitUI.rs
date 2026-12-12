use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::tempdir;

const MOD_JSON: &[u8] = include_bytes!("../../../herdr/mod.json");
const MAIN_JS: &[u8] = include_bytes!("../../../herdr/main.js");
const REPOSITORY_JS: &[u8] = include_bytes!("../../../herdr/repository.js");

const MAIN: &str =
    r#"{"id":"changes","type":"block","content":{"mod":"changes","props":{"bare":true}}}"#;

fn installer(dir: &Path) -> Command {
    let executable = dir.join(format!("herdr-gitui{}", std::env::consts::EXE_SUFFIX));
    if !executable.exists() {
        fs::copy(env!("CARGO_BIN_EXE_herdr-gitui"), &executable).unwrap();
    }
    let mut command = Command::new(executable);
    command.current_dir(dir).env("HERDR_APP_HOME", dir).env_remove("XDG_CONFIG_HOME");
    command
}

fn source(home: &Path, name: &str, layout: &str) {
    let layouts = home.join("layouts");
    fs::create_dir_all(&layouts).unwrap();
    fs::write(layouts.join(format!("{name}.json")), layout).unwrap();
}

fn read_layout(home: &Path, name: &str) -> Value {
    serde_json::from_slice(&fs::read(home.join(format!("layouts/{name}.json"))).unwrap()).unwrap()
}

#[test]
fn named_install_embeds_mod_and_leaves_source_intact() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    source(home, "main", MAIN);
    assert!(installer(home).arg("main").output().unwrap().status.success());
    assert_eq!(fs::read_to_string(home.join("layouts/main.json")).unwrap(), MAIN);
    assert_eq!(
        read_layout(home, "main-gitui"),
        json!({
            "id": "changes", "type": "column", "resizable": false, "children": [
                {"id": "gitui-button", "type": "block", "size": {"px": 32}, "content": {"mod": "gitui"}},
                {"id": "gitui-changes", "type": "block", "content": {"mod": "changes", "props": {"bare": true}}},
            ],
        })
    );
    for (name, bytes) in
        [("mod.json", MOD_JSON), ("main.js", MAIN_JS), ("repository.js", REPOSITORY_JS)]
    {
        assert_eq!(fs::read(home.join("mods/gitui").join(name)).unwrap(), bytes);
    }
}

#[test]
fn toolbar_and_changes_share_the_launcher_and_upgrade_without_duplicates() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    let tabs = json!({
        "id": "tabs", "type": "block", "size": {"px": 46}, "window_drag": true,
        "content": {"mod": "sheet-tabs", "props": {"custom": true}},
    });
    let original = format!(r#"{{"type":"column","children":[{tabs},{MAIN}]}}"#);
    source(home, "main", &original);
    let install = || {
        installer(home)
            .args(["main", "--gitui", env!("CARGO_BIN_EXE_herdr-gitui")])
            .output()
            .unwrap()
    };
    assert!(install().status.success());
    let layout = read_layout(home, "main-gitui");
    let bar = &layout["children"][0];
    assert_eq!(bar["type"], "row");
    assert_eq!(bar["id"], "tabs");
    assert_eq!(bar["size"], tabs["size"]);
    assert_eq!(bar["window_drag"], true);
    assert_eq!(bar["children"][0]["content"], tabs["content"]);
    let action = &bar["children"][1]["content"];
    let panel = &layout["children"][1]["children"][0]["content"];
    assert_eq!(action["mod"], "gitui");
    assert_eq!(action["props"]["toolbar"], "sheet-tabs");
    assert!(panel["props"]["gitui"].is_string());
    assert_eq!(action["props"]["gitui"], panel["props"]["gitui"]);
    assert!(panel["props"].get("toolbar").is_none());

    let mut previous = layout.clone();
    previous["children"][0] = tabs;
    source(home, "main-gitui", &previous.to_string());
    for _ in 0..2 {
        assert!(install().status.success());
        assert_eq!(read_layout(home, "main-gitui"), layout);
    }
    previous["children"][0]["hidden"] = json!(true);
    source(home, "main-gitui", &previous.to_string());
    assert!(!install().status.success());
    assert_eq!(read_layout(home, "main-gitui"), previous);
    assert_eq!(fs::read_to_string(home.join("layouts/main.json")).unwrap(), original);
}

#[test]
fn tab_bars_work_without_changes_and_replace_the_legacy_graph_button() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    for kind in ["tabs", "terminals-bar", "tabs-graph"] {
        let mut tabs = json!({"id":"tabs", "type":"block", "content":{"mod":kind}});
        if kind == "tabs-graph" {
            tabs["content"]["props"] = json!({"gitui":"old", "keep":true});
        }
        source(home, kind, &tabs.to_string());
        assert!(installer(home).arg(kind).output().unwrap().status.success());
        let layout = read_layout(home, &format!("{kind}-gitui"));
        let children = layout["children"].as_array().unwrap();
        assert_eq!(children.len(), 2);
        assert_eq!(children[0]["content"]["mod"], kind);
        assert_eq!(children[1]["content"]["props"]["toolbar"], kind);
        if kind == "tabs-graph" {
            assert_eq!(children[0]["content"]["props"], json!({"keep":true}));
        }
    }
}

#[test]
fn installs_k_tabs_toolbar_and_upgrades_older_layouts() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    let tabs = json!({
        "id": "tabs", "type": "block", "size": {"px": 42}, "window_drag": true,
        "content": {"mod": "k-tabs"},
    });
    let status = json!({"id": "status", "type": "block", "content": {"mod": "k-status"}});
    let changes: Value = serde_json::from_str(MAIN).unwrap();
    let original = json!({"type": "column", "children": [tabs, status, changes]});
    source(home, "k-main", &original.to_string());

    let install = || installer(home).arg("k-main").output().unwrap();
    assert!(install().status.success());
    let layout = read_layout(home, "k-main-gitui");
    let bar = &layout["children"][0];
    assert_eq!(bar["id"], "tabs");
    assert_eq!(bar["type"], "row");
    assert_eq!(bar["size"], tabs["size"]);
    assert_eq!(bar["window_drag"], true);
    assert_eq!(bar["children"][0]["content"], tabs["content"]);
    assert_eq!(bar["children"][1]["id"], "gitui-toolbar");
    assert_eq!(bar["children"][1]["content"]["props"]["toolbar"], "tabs");

    let mut old = layout.clone();
    old["children"][0] = tabs;
    for previous in [old.clone(), {
        old["children"][1] = status;
        old
    }] {
        source(home, "k-main-gitui", &previous.to_string());
        let output = install();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(read_layout(home, "k-main-gitui"), layout);
    }
    assert_eq!(read_layout(home, "k-main"), original);
}

#[test]
fn zed_appends_one_button_after_the_tab_commands() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    let tabs = json!({"id":"tabs", "type":"row", "children":[
        {"id":"tabs-strip", "type":"block", "content":{"mod":"zed-tabs"}},
        {"id":"tabs-commands", "type":"block", "content":{"mod":"zed-commands"}}
    ]});
    source(home, "zed", &tabs.to_string());
    assert!(installer(home).arg("zed").output().unwrap().status.success());
    let layout = read_layout(home, "zed-gitui");
    let children = layout["children"].as_array().unwrap();
    assert_eq!(&children[..2], tabs["children"].as_array().unwrap());
    assert_eq!(children[2]["id"], "gitui-toolbar");
}

#[test]
fn upgrades_top_only_layout_with_a_status_button_and_preserves_local_edits() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    let tabs = json!({"id":"tabs", "type":"block", "content":{"mod":"tabs"}});
    let status = json!({
        "id":"status", "type":"block", "size":{"px":28},
        "content":{"mod":"workspace-status", "props":{"capture":true}}
    });
    let original = json!({"type":"column", "children":[tabs,status]});
    source(home, "main", &original.to_string());
    let install = || installer(home).arg("main").output().unwrap();
    assert!(install().status.success());
    let layout = read_layout(home, "main-gitui");
    let bar = &layout["children"][1];
    assert_eq!(bar["id"], "status");
    assert_eq!(bar["size"], status["size"]);
    assert_eq!(bar["children"][0]["content"], status["content"]);
    assert_eq!(bar["children"][1]["content"], json!({"mod":"gitui", "props":{"toolbar":"status"}}));
    assert_eq!(layout["children"][0]["children"][1]["id"], "gitui-toolbar");

    let mut old = layout.clone();
    old["children"][1] = status;
    source(home, "main-gitui", &old.to_string());
    assert!(install().status.success());
    assert_eq!(read_layout(home, "main-gitui"), layout);
    old["children"][1]["size"]["px"] = json!(40);
    source(home, "main-gitui", &old.to_string());
    assert!(!install().status.success());
    assert_eq!(read_layout(home, "main-gitui"), old);
}

#[test]
fn status_row_keeps_existing_actions_and_gets_one_button_without_tabs() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    let status = json!({"id":"status", "type":"row", "children":[
        {"id":"status-main", "type":"block", "content":{"mod":"workspace-status"}},
        {"id":"attach", "type":"block", "content":{"mod":"attach"}}
    ]});
    source(home, "custom", &status.to_string());
    for _ in 0..2 {
        assert!(installer(home).arg("custom").output().unwrap().status.success());
        let layout = read_layout(home, "custom-gitui");
        let children = layout["children"].as_array().unwrap();
        assert_eq!(children.len(), 3);
        assert_eq!(&children[..2], status["children"].as_array().unwrap());
        assert_eq!(children[2]["id"], "gitui-status");
    }
}

fn sidebar(home: &Path, name: &str, rows: &str) {
    let dir = home.join("mods").join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("mod.json"), r#"{"place":"none"}"#).unwrap();
    fs::write(dir.join("main.js"), rows).unwrap();
}

#[test]
fn installs_address_menu_only_on_agent_rows_and_updates_the_managed_copy() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    let rows =
        r#"row.id(`ag-${a.address}`); child.id(`sub-${k.address}`); pin.id(`pin-${a.address}`);"#;
    sidebar(home, "agents", rows);
    let original = format!(r#"{{"children":[{{"content":{{"mod":"agents"}}}},{MAIN}]}}"#);
    source(home, "custom", &original);
    let install = || installer(home).arg("custom").output().unwrap();
    assert!(install().status.success());
    let mut layout = read_layout(home, "custom-gitui");
    assert_eq!(layout["children"][0]["content"]["mod"], "gitui-agents");
    assert_eq!(fs::read_to_string(home.join("layouts/custom.json")).unwrap(), original);
    assert_eq!(fs::read_to_string(home.join("mods/agents/main.js")).unwrap(), rows);
    let dir = home.join("mods/gitui-agents");
    let script = dir.join("main.js");
    let installed = fs::read_to_string(&script).unwrap();
    assert!(installed.contains(r#".on_mouse_down("right", addressMenu(a.address))"#));
    assert!(installed.contains("addressMenu(k.address)"));
    assert!(installed.contains("pin.id(`pin-${a.address}`);"));
    assert_eq!(
        fs::read(dir.join("gitui-address.js")).unwrap(),
        include_bytes!("../../../herdr/address.js")
    );

    // Reinstall over the exact layout produced by the old button-only installer.
    layout["children"][0]["content"]["mod"] = json!("agents");
    source(home, "custom-gitui", &layout.to_string());
    assert!(install().status.success());
    assert_eq!(read_layout(home, "custom-gitui")["children"][0]["content"]["mod"], "gitui-agents");

    sidebar(home, "agents", &format!("// new version\n{rows}"));
    assert!(installer(home).arg("--update").output().unwrap().status.success());
    assert!(fs::read_to_string(&script).unwrap().contains("// new version"));
    fs::write(&script, "local edit").unwrap();
    assert!(!install().status.success());
    assert_eq!(fs::read_to_string(script).unwrap(), "local edit");
}

#[test]
fn sheet_sidebar_preserves_spaces_and_adds_the_menu_to_helpers() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    let block = |part| json!({"content":{"mod":"sheet-side","props":{"part":part}}});
    let changes: Value = serde_json::from_str(MAIN).unwrap();
    let layout = json!({"children":[block("spaces"),block("agents"),changes]});
    source(home, "main", &layout.to_string());
    sidebar(home, "sheet-side", "import './agents.js';");
    let rows = home.join("mods/sheet-side/agents.js");
    fs::write(&rows, "unknown row format").unwrap();
    assert!(!installer(home).arg("main").output().unwrap().status.success());
    assert!(!home.join("mods/gitui").exists());
    assert!(!home.join("layouts/main-gitui.json").exists());
    fs::write(rows, "row.id(`agent-${a.address}`); child.id(`helper-${parent}-${k.address}`);")
        .unwrap();
    assert!(installer(home).arg("main").output().unwrap().status.success());
    let installed = read_layout(home, "main-gitui");
    assert_eq!(installed["children"][0], block("spaces"));
    assert_eq!(installed["children"][1]["content"]["mod"], "gitui-sheet-side");
    let script = fs::read_to_string(home.join("mods/gitui-sheet-side/agents.js")).unwrap();
    assert!(script.contains("addressMenu(a.address)"));
    assert!(script.contains("addressMenu(k.address)"));
}

#[test]
fn installer_finds_the_launcher_next_to_it() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    source(home, "main-graph", MAIN);
    let launcher = home.join(format!("gitui-launcher{}", std::env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_herdr-gitui"), &launcher).unwrap();
    let output = installer(home).arg("main-graph").output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let layout = read_layout(home, "main-graph-gitui");
    let path = Path::new(layout["children"][0]["content"]["props"]["gitui"].as_str().unwrap());
    assert_eq!(path.canonicalize().unwrap(), launcher.canonicalize().unwrap());
}

#[cfg(unix)]
fn standalone_installer(home: &Path) -> Command {
    use std::os::unix::fs::PermissionsExt;

    let cli = home.join("herdr-app");
    fs::write(
        &cli,
        r#"#!/bin/sh
case "$1" in
    status) [ -f status ] && read -r line < status && echo "$line" ;;
    do) [ -f status ] && [ "$2" = layout.switch ] && [ "$3" = --name ] &&
        [ -f "layouts/$4.json" ] && [ -f mods/gitui/main.js ] && echo "$4" > switched ;;
    *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();
    fs::copy(&cli, home.join("gitui-launcher")).unwrap();
    let mut command = installer(home);
    command.env("PATH", home);
    command
}

#[cfg(unix)]
fn auto_installer(home: &Path) -> Command {
    let mut command = standalone_installer(home);
    command.arg("--install");
    command
}

#[cfg(unix)]
#[test]
fn standalone_installs_then_updates_from_downloads_without_a_launcher_on_path() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    let downloads = home.join("Downloads");
    fs::create_dir(&downloads).unwrap();
    source(home, "main", MAIN);
    fs::write(home.join("status"), "{\"layout\":\"main\"}\n").unwrap();
    let mut setup = standalone_installer(home);
    let launcher = home.join("gitui-launcher");
    let output = setup.output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(fs::read_to_string(home.join("switched")).unwrap(), "main-gitui\n");

    fs::write(home.join("status"), "{\"layout\":\"main-gitui\"}\n").unwrap();
    fs::copy(home.join("herdr-app"), downloads.join("herdr-app")).unwrap();
    let script = home.join("mods/gitui/main.js");
    fs::write(&script, "old").unwrap();
    let marker = home.join("mods/gitui/.gitui-managed");
    use sha2::{Digest, Sha256};
    fs::write(marker, format!("main.js {:x}\n", Sha256::digest("old"))).unwrap();
    let output = installer(&downloads)
        .env("HERDR_APP_HOME", home)
        .env("PATH", &downloads)
        .current_dir(home)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(fs::read(script).unwrap(), MAIN_JS);
    let layout = read_layout(home, "main-gitui");
    assert_eq!(layout["children"][0]["content"]["props"]["gitui"], launcher.to_str().unwrap());
}

#[cfg(unix)]
#[test]
fn one_click_installs_and_switches_once_even_when_retried() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    source(home, "my layout", MAIN);
    let mut install = auto_installer(home);
    for name in ["my layout", "my layout-gitui"] {
        fs::write(home.join("status"), format!("{{\"layout\":\"{name}\"}}\n")).unwrap();
        let output = install.output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(String::from_utf8_lossy(&output.stdout).contains("enabled"));
        let switched = home.join("switched");
        if name == "my layout" {
            assert_eq!(fs::read_to_string(&switched).unwrap(), "my layout-gitui\n");
            fs::remove_file(switched).unwrap();
        } else {
            assert!(!switched.exists());
        }
    }
    assert!(!home.join("layouts/my layout-gitui-gitui.json").exists());
    assert_eq!(fs::read_to_string(home.join("layouts/my layout.json")).unwrap(), MAIN);
}

#[cfg(unix)]
#[test]
fn offline_install_explains_activation_and_protects_custom_files() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    let mut install = auto_installer(home);
    let output = install.output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Open Herdr App"));
    source(home, "main", MAIN);
    source(home, "main-graph", MAIN);
    let output = install.output().unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("Select the main-graph-gitui layout"));
    assert!(!home.join("switched").exists());

    let plugin = home.join("mods/gitui/main.js");
    fs::write(&plugin, "custom").unwrap();
    assert!(!install.output().unwrap().status.success());
    assert_eq!(fs::read_to_string(plugin).unwrap(), "custom");
}

#[test]
fn one_click_requires_a_launcher_before_writing_files() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    source(home, "main", MAIN);
    let output = installer(home).arg("--install").env("PATH", home).output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("gitui-launcher"));
    assert!(!home.join("mods").exists());
    assert!(!home.join("layouts/main-gitui.json").exists());
}

#[test]
fn managed_plugin_can_be_reused_without_overwriting_a_custom_layout() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    source(home, "main", MAIN);
    source(home, "other", MAIN);
    assert!(installer(home).arg("main").output().unwrap().status.success());
    assert!(installer(home).arg("other").output().unwrap().status.success());
    source(home, "other-gitui", "{}");
    assert!(!installer(home).arg("other").output().unwrap().status.success());
    assert_eq!(read_layout(home, "other-gitui"), json!({}));
}

#[test]
fn named_layout_preserves_settings_and_stores_absolute_launcher_path() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    let original = json!({
        "id": "root", "type": "row", "options": {"zed": {}, "alpha": {}},
        "children": [
            {"id": "editor", "type": "block", "content": {"mod": "terminals"}},
            {"id": "changes", "type": "block", "size": {"px": 220}, "hidden": true,
                "content": {"mod": "zed-changes", "props": {"bare": true}}},
        ],
    });
    source(home, "my layout", &original.to_string());
    let launcher = format!("GitUI launcher{}", std::env::consts::EXE_SUFFIX);
    fs::copy(env!("CARGO_BIN_EXE_herdr-gitui"), home.join(&launcher)).unwrap();
    let output = installer(home).args(["my layout", "--gitui", &launcher]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

    let mut installed = read_layout(home, "my layout-gitui");
    let panel = &installed["children"][1];
    assert_eq!(panel["id"], "changes");
    assert_eq!(panel["size"], json!({"px": 220}));
    assert_eq!(panel["hidden"], true);
    let button = &panel["children"][0]["content"];
    assert_eq!(button["mod"], "gitui");
    let path = Path::new(button["props"]["gitui"].as_str().unwrap());
    assert!(path.is_absolute());
    assert_eq!(path.canonicalize().unwrap(), home.join(launcher).canonicalize().unwrap());
    assert_eq!(panel["children"][1]["content"], original["children"][1]["content"]);
    installed["children"][1] = original["children"][1].clone();
    assert_eq!(installed, original);
    assert_eq!(
        installed["options"].as_object().unwrap().keys().collect::<Vec<_>>(),
        ["zed", "alpha"]
    );
}

#[test]
fn update_replaces_managed_files_without_touching_the_layout() {
    use sha2::{Digest, Sha256};

    let temp = tempdir().unwrap();
    let home = temp.path();
    let dir = home.join("mods/gitui");
    fs::create_dir_all(&dir).unwrap();
    // Record the files in a different order from the bundle.
    let mut old = String::new();
    for name in ["repository.js", "mod.json", "main.js"] {
        fs::write(dir.join(name), name).unwrap();
        old.push_str(&format!("{name} {:x}\n", Sha256::digest(name)));
    }
    let marker = dir.join(".gitui-managed");
    fs::write(&marker, &old).unwrap();
    source(home, "main-gitui", "custom layout");

    // One file already matches the bundle, as after an interrupted update.
    fs::write(dir.join("mod.json"), MOD_JSON).unwrap();
    assert!(installer(home).arg("--update").output().unwrap().status.success());
    assert_eq!(fs::read(dir.join("main.js")).unwrap(), MAIN_JS);
    assert_eq!(fs::read(dir.join("repository.js")).unwrap(), REPOSITORY_JS);
    assert_ne!(fs::read_to_string(marker).unwrap(), old);
    assert_eq!(fs::read_to_string(home.join("layouts/main-gitui.json")).unwrap(), "custom layout");
}

#[test]
fn update_adopts_the_unmodified_pre_manifest_plugin() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    let dir = home.join("mods/gitui");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("mod.json"), MOD_JSON).unwrap();
    fs::write(dir.join("main.js"), MAIN_JS).unwrap();
    let repository = dir.join("repository.js");
    fs::write(&repository, include_bytes!("fixtures/herdr-repository-16518b7.js")).unwrap();

    assert!(installer(home).arg("--update").output().unwrap().status.success());
    assert_eq!(fs::read(repository).unwrap(), REPOSITORY_JS);
    assert!(dir.join(".gitui-managed").is_file());
}

#[test]
fn update_does_not_install_or_overwrite_custom_files() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    let run = || assert!(installer(home).arg("--update").output().unwrap().status.success());
    run();
    assert!(!home.join("mods").exists());

    source(home, "main", MAIN);
    assert!(installer(home).arg("main").output().unwrap().status.success());
    let file = home.join("mods/gitui/main.js");
    fs::write(&file, "custom plugin").unwrap();
    run();
    assert_eq!(fs::read_to_string(file).unwrap(), "custom plugin");
}

#[test]
fn refuses_to_overwrite_either_destination() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    source(home, "main", MAIN);
    let target = home.join("layouts/main-gitui.json");
    let mod_dir = home.join("mods/gitui");

    fs::write(&target, "existing layout").unwrap();
    assert!(!installer(home).arg("main").output().unwrap().status.success());
    assert_eq!(fs::read_to_string(&target).unwrap(), "existing layout");
    assert!(!home.join("mods").exists());

    fs::remove_file(&target).unwrap();
    fs::create_dir_all(&mod_dir).unwrap();
    fs::write(mod_dir.join("main.js"), "existing mod").unwrap();
    assert!(!installer(home).arg("main").output().unwrap().status.success());
    assert_eq!(fs::read_to_string(mod_dir.join("main.js")).unwrap(), "existing mod");
    assert!(!target.exists());
}

#[test]
fn rejects_invalid_inputs_before_installing() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    source(home, "main", MAIN);
    for args in [vec!["../main"], vec![r"..\main"], vec!["--gitui"], vec!["--gitui", "missing"]] {
        assert!(!installer(home).args(args).output().unwrap().status.success());
    }
    for layout in [
        "invalid JSON".into(),
        json!({"type": "column", "children": []}).to_string(),
        format!(r#"{{"type":"column","children":[{MAIN},{MAIN}]}}"#),
        format!(r#"{{"type":"column","children":[{MAIN},{{"id":"gitui-button"}}]}}"#),
        format!(r#"{{"type":"column","children":[{MAIN},{{"id":"gitui-toolbar"}}]}}"#),
    ] {
        source(home, "main", &layout);
        assert!(!installer(home).arg("main").output().unwrap().status.success());
    }
    assert!(!home.join("mods").exists());
    assert!(!home.join("layouts/main-gitui.json").exists());
}

#[test]
fn finds_herdr_home_via_xdg_then_user_profile_not_appdata() {
    let temp = tempdir().unwrap();
    let user = temp.path();
    let xdg = user.join("xdg");
    let xdg_home = xdg.join("herdr-app");
    let profile_home = user.join(".config/herdr-app");
    source(&xdg_home, "main", MAIN);
    source(&profile_home, "main", MAIN);

    let mut command = installer(user);
    command
        .arg("main")
        .env_remove("HERDR_APP_HOME")
        .env("XDG_CONFIG_HOME", &xdg)
        .env("HOME", user)
        .env("USERPROFILE", user)
        .env("APPDATA", user.join("appdata"));
    assert!(command.output().unwrap().status.success());
    assert!(xdg_home.join("layouts/main-gitui.json").is_file());
    assert!(!profile_home.join("layouts/main-gitui.json").exists());

    command.env("XDG_CONFIG_HOME", "");
    assert!(command.output().unwrap().status.success());
    assert!(profile_home.join("layouts/main-gitui.json").is_file());
}
