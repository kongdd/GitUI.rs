use gitui_rs::session::{ProjectLocation, Session};
use tempfile::tempdir;

use super::{Startup, open_saved, restore_projects};
use crate::workspace::tests::{commit_file, repository};

#[test]
fn startup_restores_the_active_first_page_without_a_window() {
    let dir = tempdir().unwrap();
    let [inactive, active] = ["inactive", "active"].map(|name| repository(&dir.path().join(name)));
    commit_file(&active, "one\n", "first");
    let session = dir.path().join("session.json");
    Session {
        projects: vec![inactive.into(), active.clone().into()],
        active: Some(active.clone().into()),
        ..Session::default()
    }
    .save(&session)
    .unwrap();

    let (startup, work) = Startup::prepare(Vec::new(), None, Some(session));
    std::thread::spawn(work).join().unwrap();
    let restored = startup.restored.try_recv().unwrap();
    let tree = restored.loaded.unwrap();
    assert_eq!(restored.active, 1);
    assert_eq!(tree.repo.root(), active);
    assert_eq!(tree.catalog.commits[0].subject, "first");
    assert!(!tree.catalog.history_loaded);
}

#[test]
fn unreachable_active_ssh_tab_is_kept_when_restoring_a_local_tab() {
    let dir = tempdir().unwrap();
    let local = ProjectLocation::from(repository(&dir.path().join("local")));
    let remote = ProjectLocation::Ssh { ssh: "ssh://dev@lab:2222/srv/repo".parse().unwrap() };
    let projects = vec![local, remote.clone()];
    let session = dir.path().join("session.json");
    Session { projects: projects.clone(), active: Some(remote.clone()), ..Session::default() }
        .save(&session)
        .unwrap();

    let restored =
        restore_projects(Some(&session), Vec::new(), &Default::default(), |location, settings| {
            if location == &remote {
                anyhow::bail!("SSH is offline");
            }
            open_saved(location, settings)
        });
    assert_eq!(restored.locations, projects);
    assert!(restored.loaded.is_some());
    assert_eq!(restored.active, 0);
    assert_eq!(restored.warning.as_deref(), Some("SSH is offline"));
}
