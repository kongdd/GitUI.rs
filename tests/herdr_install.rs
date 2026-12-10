use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::tempdir;

const MAIN: &str =
    r#"{"id":"changes","type":"block","content":{"mod":"changes","props":{"bare":true}}}"#;

fn installer(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_herdr-gitui"));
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
