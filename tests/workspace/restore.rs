use gitui_rs::session::Session;
use tempfile::tempdir;

use super::Startup;
use crate::workspace::tests::{commit_file, repository};

#[test]
fn startup_restores_the_active_first_page_without_a_window() {
    let dir = tempdir().unwrap();
    let [inactive, active] = ["inactive", "active"].map(|name| repository(&dir.path().join(name)));
    commit_file(&active, "one\n", "first");
    let session = dir.path().join("session.json");
    Session { projects: vec![inactive, active.clone()], active: Some(active.clone()) }
        .save(&session)
        .unwrap();

    let (startup, work) = Startup::prepare(Vec::new(), None, Some(session));
    std::thread::spawn(work).join().unwrap();
    let restored = startup.restored.try_recv().unwrap();
    let (index, tree) = restored.loaded.unwrap();
    assert_eq!(index, 1);
    assert_eq!(tree.repo.root(), active);
    assert_eq!(tree.catalog.commits[0].subject, "first");
    assert!(!tree.catalog.history_loaded);
}
