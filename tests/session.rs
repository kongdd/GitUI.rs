use gitui_rs::session::{ProjectLocation, Session};

#[test]
fn saves_project_order_and_active_project() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("GitUI/session.json");
    let local = ProjectLocation::Local("/Volumes/NAS/项目 A".into());
    let remote =
        ProjectLocation::Ssh { ssh: "ssh://dev@[::1]:2222/projects/app%20%23%25".parse().unwrap() };
    let session = Session {
        projects: vec![local, remote.clone(), ProjectLocation::Local("/tmp/project\nB".into())],
        last_ssh: remote.ssh_location().cloned(),
        active: Some(remote),
    };
    assert_eq!(Session::load(&path).unwrap(), Session::default());
    session.save(&path).unwrap();
    assert_eq!(Session::load(&path).unwrap(), session);

    Session::default().save(&path).unwrap();
    assert_eq!(Session::load(&path).unwrap(), Session::default());
}

#[test]
fn loads_legacy_local_paths() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.json");
    std::fs::write(&path, r#"{"projects":["/tmp/repo"],"active":"/tmp/repo"}"#).unwrap();
    let local = ProjectLocation::Local("/tmp/repo".into());
    assert_eq!(
        Session::load(&path).unwrap(),
        Session { projects: vec![local.clone()], active: Some(local), ..Session::default() }
    );
}

#[test]
fn warm_only_the_recent_open_host_without_guessing_across_accounts_or_ports() {
    let project = |url: &str| ProjectLocation::Ssh { ssh: url.parse().unwrap() };
    let a = project("ssh://dev@mac:2222/a");
    let b = project("ssh://dev@mac:2222/b");
    let local = ProjectLocation::Local("/tmp/local".into());
    let mut session = Session {
        projects: vec![a.clone(), b.clone(), local.clone()],
        active: Some(local),
        last_ssh: None,
    };
    assert_eq!(session.ssh_to_warm(), a.ssh_location()); // Legacy, just one host.
    let other = project("ssh://dev@mac:2223/c");
    session.projects.insert(0, other.clone());
    assert!(session.ssh_to_warm().is_none());
    session.last_ssh = b.ssh_location().cloned();
    assert_eq!(session.ssh_to_warm(), a.ssh_location());
    session.active = Some(other.clone());
    assert_eq!(session.ssh_to_warm(), other.ssh_location());
    session.active = None;
    session.projects = vec![other, project("ssh://ops@mac:2222/d")];
    assert!(session.ssh_to_warm().is_none());
}

#[test]
fn invalid_session_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.json");
    std::fs::write(&path, "{").unwrap();
    assert!(Session::load(&path).is_err());
}
