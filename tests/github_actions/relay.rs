use super::*;
use std::os::unix::fs::PermissionsExt;

#[test]
fn same_user_gets_only_check_summaries_without_repository_approval() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gh");
    fs::write(
        &path,
        r#"#!/bin/sh
set -eu
[ "$1 $2" = 'api graphql' ]
[ "$7" = 'owner=acme' ]
[ "$9" = 'name=app' ] || [ "$9" = 'name=tools' ]
printf '%s' '{"data":{"repository":{"object":{"statusCheckRollup":{"contexts":{"nodes":[{"__typename":"StatusContext","state":"SUCCESS","description":"private"}]}}}}}}'
"#,
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let gh = Gh::Local(path);
    let socket = dir.path().join("socket");
    let listener = UnixListener::bind(&socket).unwrap();
    for slug in ["acme/app", "acme/tools"] {
        let mut client = UnixStream::connect(&socket).unwrap();
        let (mut server, _) = listener.accept().unwrap();
        writeln!(client, "{slug} {}", "a".repeat(40)).unwrap();
        respond(&mut server, || Ok(gh.clone())).unwrap();
        let mut line = String::new();
        BufReader::new(client).read_line(&mut line).unwrap();
        assert!(line.starts_with("gitui-ci:"));
        assert!(line.contains("\"passed\":1"));
        assert!(!line.contains("private"));
    }
}

#[test]
fn relay_rejects_invalid_repositories_and_non_commit_requests() {
    for slug in ["acme", "acme/..", "acme/app/extra", "acme/*"] {
        assert!(parse_request(&format!("{slug} {}\n", "a".repeat(40))).is_err());
    }
    for id in ["approve", "HEAD", "--help", "abc", &"x".repeat(40)] {
        assert!(parse_request(&format!("acme/app {id}\n")).is_err());
    }
}

#[test]
fn idle_agent_releases_workers_without_traffic() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("socket");
    run(UnixListener::bind(socket).unwrap(), 5).unwrap();
}

#[test]
fn stalled_gh_cannot_hold_a_relay_worker() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gh");
    fs::write(&path, "#!/bin/sh\nexec sleep 10\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let start = std::time::Instant::now();
    let error = checks::summary(
        &Gh::Local(path),
        "https://github.com/acme/app",
        &"a".repeat(40),
        Some(Duration::from_millis(100)),
    )
    .unwrap_err();
    assert!(error.to_string().contains("GitHub CLI timed out"));
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn desktop_errors_never_expose_gh_output() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("socket");
    let listener = UnixListener::bind(&socket).unwrap();
    let mut client = UnixStream::connect(&socket).unwrap();
    let (mut server, _) = listener.accept().unwrap();
    writeln!(client, "acme/app {}", "a".repeat(40)).unwrap();
    respond(&mut server, || anyhow::bail!("private detail")).unwrap();
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line).unwrap();
    assert_eq!(line, "error Darwin relay\n");
}
