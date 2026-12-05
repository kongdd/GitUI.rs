use gitui_rs::session::Session;

#[test]
fn saves_project_order_and_active_project() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("GitUI/session.json");
    let session = Session {
        projects: vec!["/Volumes/NAS/项目 A".into(), "/tmp/project\nB".into()],
        active: Some("/Volumes/NAS/项目 A".into()),
    };
    assert_eq!(Session::load(&path).unwrap(), Session::default());
    session.save(&path).unwrap();
    assert_eq!(Session::load(&path).unwrap(), session);

    Session::default().save(&path).unwrap();
    assert_eq!(Session::load(&path).unwrap(), Session::default());
}

#[test]
fn invalid_session_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.json");
    std::fs::write(&path, "{").unwrap();
    assert!(Session::load(&path).is_err());
}
