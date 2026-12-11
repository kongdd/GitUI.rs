use super::*;

#[test]
fn classifies_cli_paths_and_ssh_urls_without_rewriting_them() {
    let paths = ["./本地 # %.git", r"C:\repos\git ui", "./ssh://local"];
    let ssh = ["ssh://dev@[::1]:2222/仓%20%23%25", "ssh://other@host:2223/repo"];
    let request =
        OpenRequest::from_args([paths[0], ssh[0], paths[1], ssh[1], paths[2]].map(OsString::from));
    assert_eq!(request.paths, paths.map(PathBuf::from));
    assert_eq!(request.ssh, ssh.map(|url| SshRequest::Direct(url.into())));
}

#[test]
fn classifies_ssh_shorthand_without_breaking_local_paths() {
    let paths =
        ["./repo:part", "/tmp/repo:part", r"C:\repos\git ui", "D:/repo", "https://example.com"];
    let shorthand = ["mac:address", "dev@[::1]:/srv/repo", "mac:~/app", "mac:"];
    let request = OpenRequest::from_args(paths.into_iter().chain(shorthand).map(OsString::from));
    assert_eq!(request.paths, paths.map(PathBuf::from));
    assert_eq!(
        request.ssh,
        ["ssh://mac:~/address", "ssh://dev@[::1]:/srv/repo", "ssh://mac:~/app", "ssh://mac:~"]
            .map(|url| SshRequest::Direct(url.into()))
    );
}

#[test]
fn no_cli_arguments_leave_startup_request_empty() {
    let request = OpenRequest::from_args([]);
    assert!(request.paths.is_empty());
    assert!(request.ssh.is_empty());
}

#[cfg(unix)]
#[test]
fn preserves_non_utf8_cli_paths() {
    use std::os::unix::ffi::OsStringExt;

    let path = OsString::from_vec(b"repo-\xff".to_vec());
    let request = OpenRequest::from_args([path.clone()]);
    assert_eq!(request.paths, [PathBuf::from(path)]);
    assert!(request.ssh.is_empty());
}

#[test]
fn decodes_file_and_ssh_events_without_consuming_inner_escapes() {
    let path = std::env::temp_dir().join("本地 # %.git");
    let request = OpenRequest::from_urls(vec![
        Url::from_file_path(&path).unwrap().into(),
        format!(
            "{SSH_EVENT}ssh%3A%2F%2Fdev%40%5B%3A%3A1%5D%3A2222%2F%E4%BB%93%20%2520%2523%2525%3F%20"
        ),
        format!("{SSH_EVENT}ssh%3A%2F%2Fsecond%2Frepo"),
    ]);
    assert_eq!(request.paths, [path]);
    assert_eq!(
        request.ssh,
        ["ssh://dev@[::1]:2222/仓 %20%23%25? ", "ssh://second/repo"]
            .map(|url| SshRequest::Confirm(url.into()))
    );
}

#[test]
fn ignores_unrelated_or_invalid_events() {
    let request = OpenRequest::from_urls(vec![
        "https://example.com".into(),
        "ssh://host/repo".into(),
        "gitui:///C:/repo".into(),
        "gitui://other?url=ssh%3A%2F%2Fhost%2Frepo".into(),
        format!("{SSH_EVENT}https%3A%2F%2Fexample.com"),
        format!("{SSH_EVENT}ssh%3A%2F%2Fhost%2F%FF"),
    ]);
    assert!(request.paths.is_empty());
    assert!(request.ssh.is_empty());
}
