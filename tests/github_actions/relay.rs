use super::*;

#[test]
fn only_exact_repositories_and_commit_ids_are_allowed() {
    let repos = "acme/App\nacme/tools\n";
    assert!(allowed(repos, "acme/app"));
    assert!(allowed(repos, "acme/tools"));
    for slug in ["acme", "acme/private", "other/app", "acme/app/extra", "acme/*"] {
        assert!(!allowed(repos, slug));
    }
}

#[test]
fn only_the_summary_crosses_the_socket_and_revocation_is_immediate() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let repos = dir.path().join("repos");
    fs::write(&repos, "acme/app").unwrap();
    let path = dir.path().join("gh");
    fs::write(
        &path,
        r#"#!/bin/sh
set -eu
[ "$1 $2" = 'api graphql' ]
[ "$7 $9" = 'owner=acme name=app' ]
printf '%s' '{"data":{"repository":{"object":{"statusCheckRollup":{"contexts":{"nodes":[{"__typename":"StatusContext","state":"SUCCESS","description":"private"}]}}}}}}'
"#,
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let gh = Gh::Local(path);
    let (mut client, mut server) = UnixStream::pair().unwrap();
    let request = format!("acme/app {}\n", "a".repeat(40));
    let session = Mutex::default();
    let no_prompt = |_: &str| panic!("unexpected consent request");
    for id in ["HEAD", "--help", "abc", &"x".repeat(40)] {
        writeln!(client, "acme/app {id}").unwrap();
        assert!(respond(&mut server, &repos, &gh, &session, no_prompt).is_err());
    }
    client.write_all(request.as_bytes()).unwrap();
    respond(&mut server, &repos, &gh, &session, no_prompt).unwrap();
    let mut line = String::new();
    BufReader::new(&client).read_line(&mut line).unwrap();
    assert!(line.starts_with("gitui-ci:"));
    assert!(line.contains("\"passed\":1"));
    assert!(!line.contains("private"));

    fs::remove_file(repos.as_path()).unwrap();
    client.write_all(request.as_bytes()).unwrap();
    assert!(respond(&mut server, &repos, &gh, &session, no_prompt).is_err());
}

#[test]
fn desktop_approval_is_explicit_and_scoped_to_one_repository() {
    let dir = tempfile::tempdir().unwrap();
    let gh = Gh::Local(dir.path().join("unused"));
    let session = Mutex::default();
    let (mut client, mut server) = UnixStream::pair().unwrap();
    for (allow, answer) in [(false, "denied"), (true, "approved")] {
        writeln!(client, "acme/app approve").unwrap();
        respond(&mut server, dir.path(), &gh, &session, |_| allow).unwrap();
        let mut line = String::new();
        BufReader::new(&client).read_line(&mut line).unwrap();
        assert_eq!(line.trim(), answer);
        assert_eq!(session.lock().unwrap().contains("acme/app"), allow);
        assert!(!session.lock().unwrap().contains("acme/other"));
    }
}
