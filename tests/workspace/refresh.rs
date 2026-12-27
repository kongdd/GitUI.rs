use std::{fs, path::Path};

use gitui_rs::git::{Area, Change, ChangedFile, RefreshScope, Repository};
use tempfile::tempdir;

use super::{Catalog, Page, Refresh, Worktree, watch_ssh};
use crate::workspace::tests::{commit_file, git, inspect, open_workspace, repository, update};

#[test]
fn ssh_first_page_shows_changes_without_history_or_line_counts() {
    let dir = tempdir().unwrap();
    let root = repository(&dir.path().join("repo"));
    commit_file(&root, "before\n", "Initial file");
    fs::write(root.join("file.txt"), "after\n").unwrap();
    let repo = Repository::open(&root).unwrap();

    let first = Catalog::new(repo.status_paths().unwrap(), Default::default());
    assert!(first.status_pending);
    assert!(!first.history_loaded);
    assert!(first.commits.is_empty());
    assert!(first.locations.is_empty());
    assert!(first.initial_page() == Page::Working);
    let [change] = first.status.changes.as_slice() else { panic!("expected the changed file") };
    assert_eq!(change.file.path, Path::new("file.txt"));
    assert!(change.file.stats.is_none());
}

#[test]
fn ssh_initial_history_and_stats_load_even_when_polling_is_off() {
    let dir = tempdir().unwrap();
    let root = repository(&dir.path().join("repo"));
    commit_file(&root, "before\n", "Initial file");
    fs::write(root.join("file.txt"), "after\n").unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![root]);
    app.run_until_parked();

    let repo = inspect(&window, |this, _| this.tree().unwrap().repo.clone());
    let catalog = Catalog::new(repo.status_paths().unwrap(), Default::default());
    update(&mut window, move |this, _, cx| {
        let tab = this.replace_tree(Worktree::from_catalog(repo.clone(), catalog));
        tab.fresh_ssh_status = true;
        let initial = tab.ssh_initial_refresh();
        assert!(initial.is_none());
        this.watch = Some(cx.spawn(async move |this, cx| {
            watch_ssh(this, cx, repo, initial, None).await.unwrap();
        }));
    });
    app.run_until_parked();
    inspect(&window, |this, _| {
        let catalog = &this.tree().unwrap().catalog;
        assert!(catalog.history_loaded);
        assert!(!catalog.status_pending);
        assert_eq!(catalog.commits[0].subject, "Initial file");
        let stats = catalog.status.changes[0].file.stats.unwrap();
        assert_eq!((stats.additions, stats.deletions), (1, 1));
    });
}

#[test]
fn ssh_reactivation_refreshes_files_once_without_polling_or_blocking() {
    let dir = tempdir().unwrap();
    let root = repository(&dir.path().join("repo"));
    commit_file(&root, "before\n", "Initial file");
    let (app, mut window) = open_workspace(dir.path(), vec![root.clone()]);
    app.run_until_parked();

    // Replace the local watcher so only the SSH activation can observe this change.
    update(&mut window, |this, _, cx| {
        this.watch = None;
        fs::write(root.join("late.txt"), "new change").unwrap();
        let tab = this.tab_mut().unwrap();
        assert!(tab.tree.catalog.history_loaded);
        let repo = tab.tree.repo.clone();
        let initial = tab.ssh_initial_refresh();
        this.watch = Some(cx.spawn(async move |this, cx| {
            watch_ssh(this, cx, repo, initial, None).await.unwrap();
        }));
        assert!(!this.busy);
        assert!(!this.tree().unwrap().catalog.status.has_changes());
    });
    app.run_until_parked();
    inspect(&window, |this, _| {
        let changes = &this.tree().unwrap().catalog.status.changes;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].file.path, Path::new("late.txt"));
    });
}

#[test]
fn ssh_clean_first_page_shows_head_before_history_and_rescans_on_retry() {
    let dir = tempdir().unwrap();
    let root = repository(&dir.path().join("repo"));
    commit_file(&root, "before\n", "Initial file");
    let (app, mut window) = open_workspace(dir.path(), vec![root.clone()]);
    app.run_until_parked();

    let repo = Repository::open(&root).unwrap();
    let catalog = Catalog::new(repo.status_paths().unwrap(), Default::default());
    fs::write(root.join("late.txt"), "new change").unwrap();
    update(&mut window, move |this, _, cx| {
        let tab = this.replace_tree(Worktree::from_catalog(repo.clone(), catalog));
        tab.provisional_page = true;
        tab.fresh_ssh_status = true;
        let first = tab.ssh_initial_refresh().unwrap();
        let catalog = tab.tree.catalog.clone();
        let head = catalog.refresh(&repo, &first).unwrap();
        assert!(!head.history_loaded);
        assert!(std::sync::Arc::ptr_eq(&head.status, &catalog.status));
        tab.apply_refresh(head, &first, cx);
        assert!(tab.tree.page == Page::Commit(0));
        assert_eq!(tab.tree.commit_files[0].path, Path::new("file.txt"));
        let history = tab.tree.catalog.refresh_history(&repo, None).unwrap();
        assert!(history.history_loaded);
        assert!(std::sync::Arc::ptr_eq(&history.status, &catalog.status));
        let retry = tab.ssh_initial_refresh().unwrap();
        let current = tab.tree.catalog.refresh(&repo, &retry).unwrap();
        assert_eq!(current.status.changes[0].file.path, Path::new("late.txt"));
    });
}

#[test]
fn new_branch_waits_for_its_own_head_before_amend() {
    let dir = tempdir().unwrap();
    let root = repository(&dir.path().join("repo"));
    commit_file(&root, "before\n", "Initial file");
    let repo = Repository::open(&root).unwrap();
    let previous = Catalog::load(&repo, Default::default(), None).unwrap();
    git(&root, &["switch", "-c", "topic"]);
    commit_file(&root, "after\n", "Topic commit");

    let first = previous.refresh(&repo, &Refresh::Paths).unwrap();
    assert_eq!(first.status.branch, "topic");
    assert!(first.status_pending);
    let current = first.refresh_history(&repo, None).unwrap();
    assert!(!current.status_pending);
    assert_eq!(current.head, repo.head_id().unwrap());
}

#[test]
fn unchanged_poll_preserves_removal_confirmation_but_a_path_event_cancels_it() {
    let changes = [Change {
        area: Area::Working,
        file: ChangedFile { path: "draft".into(), old_path: None, code: 'M', stats: None },
    }];
    assert!(!Refresh::LocalPoll.invalidates_removal(&changes, &changes));
    assert!(Refresh::LocalPoll.invalidates_removal(&changes, &[]));

    let event = Refresh::Watch(RefreshScope::Paths([changes[0].file.path.clone()].into()));
    assert!(event.invalidates_removal(&changes, &changes));
}
