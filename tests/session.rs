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
        Session { projects: vec![local.clone()], active: Some(local) }
    );
}

#[test]
fn invalid_session_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.json");
    std::fs::write(&path, "{").unwrap();
    assert!(Session::load(&path).is_err());
}
