use super::*;

#[test]
fn ssh_review_uses_the_same_host_for_the_project_and_line() {
    let host = Host { user: Some("dev".into()), name: "::1".into(), port: Some(2222) };
    let root = Path::new("/srv/my repo");
    let file = Path::new("src/path #%.rs");
    let authority = vscode_authority(&host);
    let base = format!("vscode-remote://ssh-remote+{authority}/srv/my%20repo");
    let [project, file_args] = ReviewEditor::VsCode.ssh_review_args(&host, root, file, 12).unwrap();
    assert_eq!(project, [format!("--folder-uri={base}")]);
    assert_eq!(&file_args[..2], ["--reuse-window", "--goto"]);
    assert_eq!(file_args[2], format!("--file-uri={base}/src/path%20%23%25.rs:12:1"));

    let [project, file_args] = ReviewEditor::Zed.ssh_review_args(&host, root, file, 12).unwrap();
    assert_eq!(project, ["ssh://dev@[::1]:2222/srv/my%20repo"]);
    assert_eq!(
        file_args,
        ["--existing", "ssh://dev@[::1]:2222/srv/my%20repo/src/path%20%23%25.rs:12:1"]
    );
}

#[test]
fn ssh_review_rejects_paths_outside_the_worktree_and_zero_lines() {
    let host = Host { user: None, name: "lab".into(), port: None };
    let root = Path::new("/repo");
    for path in ["", "/outside", "../outside", "src/../../outside"] {
        assert!(ReviewEditor::VsCode.ssh_review_args(&host, root, Path::new(path), 1).is_err());
    }
    assert!(ReviewEditor::Zed.ssh_review_args(&host, root, Path::new("file.rs"), 0).is_err());
    assert_eq!(file_path(Path::new("/"), Path::new(r"dir/a\b")).unwrap(), r"/dir/a\b");
}
