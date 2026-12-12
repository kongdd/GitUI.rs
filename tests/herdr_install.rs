use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::tempdir;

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
fn default_install_embeds_mod_and_leaves_source_intact() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    source(home, "main", MAIN);
    assert!(installer(home).output().unwrap().status.success());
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
    for (name, bytes) in [
        ("mod.json", &include_bytes!("../herdr/mod.json")[..]),
        ("main.js", &include_bytes!("../herdr/main.js")[..]),
        ("repository.js", &include_bytes!("../herdr/repository.js")[..]),
    ] {
        assert_eq!(fs::read(home.join("mods/gitui").join(name)).unwrap(), bytes);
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
        include_bytes!("../herdr/address.js")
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
    assert!(!installer(home).output().unwrap().status.success());
    assert!(!home.join("mods/gitui").exists());
    assert!(!home.join("layouts/main-gitui.json").exists());
    fs::write(rows, "row.id(`agent-${a.address}`); child.id(`helper-${parent}-${k.address}`);")
        .unwrap();
    assert!(installer(home).output().unwrap().status.success());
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
    fs::copy(env!("CARGO_BIN_EXE_gitui-launcher"), &launcher).unwrap();
    let output = installer(home).arg("main-graph").output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let layout = read_layout(home, "main-graph-gitui");
    let path = Path::new(layout["children"][0]["content"]["props"]["gitui"].as_str().unwrap());
    assert_eq!(path.canonicalize().unwrap(), launcher.canonicalize().unwrap());
}

#[cfg(unix)]
fn auto_installer(home: &Path) -> Command {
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
    command.arg("--install").env("PATH", home);
    command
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
    assert!(installer(home).output().unwrap().status.success());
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
    fs::write(dir.join("mod.json"), include_bytes!("../herdr/mod.json")).unwrap();
    assert!(installer(home).arg("--update").output().unwrap().status.success());
    assert_eq!(fs::read(dir.join("main.js")).unwrap(), include_bytes!("../herdr/main.js"));
    assert_eq!(
        fs::read(dir.join("repository.js")).unwrap(),
        include_bytes!("../herdr/repository.js")
    );
    assert_ne!(fs::read_to_string(marker).unwrap(), old);
    assert_eq!(fs::read_to_string(home.join("layouts/main-gitui.json")).unwrap(), "custom layout");
}

#[test]
fn update_adopts_the_unmodified_pre_manifest_plugin() {
    let temp = tempdir().unwrap();
    let home = temp.path();
    let dir = home.join("mods/gitui");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("mod.json"), include_bytes!("../herdr/mod.json")).unwrap();
    fs::write(dir.join("main.js"), include_bytes!("../herdr/main.js")).unwrap();
    let repository = dir.join("repository.js");
    fs::write(&repository, include_bytes!("fixtures/herdr-repository-16518b7.js")).unwrap();

    assert!(installer(home).arg("--update").output().unwrap().status.success());
    assert_eq!(fs::read(repository).unwrap(), include_bytes!("../herdr/repository.js"));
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
    assert!(installer(home).output().unwrap().status.success());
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
    assert!(!installer(home).output().unwrap().status.success());
    assert_eq!(fs::read_to_string(&target).unwrap(), "existing layout");
    assert!(!home.join("mods").exists());

    fs::remove_file(&target).unwrap();
    fs::create_dir_all(&mod_dir).unwrap();
    fs::write(mod_dir.join("main.js"), "existing mod").unwrap();
    assert!(!installer(home).output().unwrap().status.success());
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
    ] {
        source(home, "main", &layout);
        assert!(!installer(home).output().unwrap().status.success());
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
