use serde_json::{Value, json};

use super::*;

fn space(name: &str, machine: Option<&str>, folder: &str, tabs: &[Value]) -> Value {
    json!({ "name": name, "machine": machine, "folder": folder, "tabs": tabs })
}

fn tab(id: &str, active: bool, terminal: &str) -> Value {
    json!({ "id": id, "active": active, "terminals": [{ "terminal": terminal }] })
}

fn find<'a>(
    spaces: &'a Spaces,
    cwds: &[(&str, &str)],
    root: &str,
    machines: Option<&[String]>,
) -> Option<&'a str> {
    let terminals: Vec<_> =
        cwds.iter().map(|(address, cwd)| json!({ "address": address, "cwd": cwd })).collect();
    let terminals = serde_json::from_value(json!({ "terminals": terminals })).unwrap();
    matching_tab(spaces, &terminals, Path::new(root), machines)
}

fn spaces(rows: &[Value]) -> Spaces {
    serde_json::from_value(json!({ "spaces": rows })).unwrap()
}

#[test]
fn local_prefers_the_repository_tab_over_the_stale_folder_and_other_hosts() {
    let spaces = spaces(&[
        space("GitUI.rs", None, "/home/me", &[tab("repo-tab", false, "t1")]),
        space("other", None, "/repos/GitUI.rs", &[tab("stale-folder", true, "t2")]),
        space("GitUI.rs", Some("amd"), "/repos/GitUI.rs", &[tab("remote", true, "amd/t1")]),
    ]);
    let cwds =
        [("t1", "/repos/GitUI.rs/src"), ("t2", "/repos/other"), ("amd/t1", "/repos/GitUI.rs")];
    assert_eq!(find(&spaces, &cwds, "/repos/GitUI.rs", None), Some("repo-tab"));
}

#[test]
fn remote_matches_the_ssh_target_and_worktree_not_the_path_on_another_machine() {
    let machines = serde_json::from_value(json!({ "machines": [
        { "name": "amd", "target": "dev@build:2222", "via": false },
        { "name": "p520", "target": "dev@build:2223", "via": false },
        { "name": "proxy", "target": "dev@build:2222", "via": true }
    ] }))
    .unwrap();
    let names = machine_names(machines, "dev@build:2222");
    assert_eq!(names, ["amd"]);
    let spaces = spaces(&[
        space("project", None, "/repos/project", &[tab("local", true, "t1")]),
        space("project", Some("p520"), "/repos/project", &[tab("wrong-host", true, "p520/t1")]),
        space(
            "project",
            Some("amd"),
            "/home/dev",
            &[tab("amd/main", true, "amd/t1"), tab("amd/worktree", false, "amd/t2")],
        ),
    ]);
    let cwd = "/repos/project-feature";
    let cwds = [("t1", cwd), ("p520/t1", cwd), ("amd/t1", "/repos/project"), ("amd/t2", cwd)];
    assert_eq!(find(&spaces, &cwds, cwd, Some(&names)), Some("amd/worktree"));
    assert_eq!(find(&spaces, &cwds, cwd, Some(&[])), None);
}

#[test]
fn uses_the_active_tab_when_only_the_space_folder_matches() {
    let spaces = spaces(&[space(
        "project",
        None,
        "/repos/project",
        &[tab("active", true, "t1"), tab("other", false, "t2")],
    )]);
    assert_eq!(find(&spaces, &[], "/repos/project", None), Some("active"));
}

#[test]
fn rejects_same_name_and_sibling_path() {
    let spaces =
        spaces(&[space("project", None, "/elsewhere/project", &[tab("other", true, "t1")])]);
    assert_eq!(find(&spaces, &[("t1", "/repos/project-copy")], "/repos/project", None), None);
}
