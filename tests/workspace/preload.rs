use std::sync::Arc;

use gitui_rs::session::ProjectLocation;
use gpui::{AppContext, Context, MouseButton};
use tempfile::tempdir;

use super::{Catalog, PendingPage, Preload, Project, Repository, Workspace, Worktree};
use crate::workspace::tests::{commit_file, inspect, open_workspace, repository, update};

fn deferred<T: Clone + Send + 'static>(
    cx: &Context<Workspace>,
) -> (async_channel::Sender<T>, Preload<T>) {
    use futures_util::FutureExt;

    let (send, receive) = async_channel::bounded(1);
    let load = cx.background_spawn(async move { Ok(receive.recv().await.unwrap()) }).shared();
    (send, load)
}

#[test]
fn batch_open_updates_inactive_badges_without_switching_tabs() {
    let dir = tempdir().unwrap();
    let [active, dirty, clean] =
        ["active", "dirty", "clean"].map(|name| repository(&dir.path().join(name)));
    std::fs::write(dirty.join("untracked"), "change").unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![active.clone()]);
    app.run_until_parked();

    let paths = vec![
        dirty.clone(),
        clean.clone(),
        dirty.clone(),
        active.clone(),
        dir.path().join("missing"),
    ];
    update(&mut window, |this, window, cx| this.open(paths, window, cx));
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert_eq!(this.tree().unwrap().repo.root(), active);
        assert_eq!(this.tabs.len(), 3);
        for (tab, path, changed) in [(&this.tabs[1], dirty, true), (&this.tabs[2], clean, false)] {
            assert_eq!(tab.local_path(), Some(path.as_path()));
            assert!(tab.loaded().is_none());
            assert_eq!(tab.has_changes(), changed);
        }
        assert!(this.error.as_ref().unwrap().contains("missing"));
    });
}

#[test]
fn reopening_local_tab_focuses_its_absolute_path_without_running_git() {
    let dir = tempdir().unwrap();
    let [first, second] = ["first", "second"].map(|name| repository(&dir.path().join(name)));
    let (app, mut window) = open_workspace(dir.path(), vec![first.clone(), second.clone()]);
    app.run_until_parked();
    update(&mut window, |this, window, cx| this.switch_tab(0, window, cx));
    app.run_until_parked();

    update(&mut window, |this, window, cx| {
        this.open(vec![second.clone()], window, cx);
        assert_eq!(this.tree().unwrap().repo.root(), second);
        assert!(!this.busy);

        this.error = Some("keep this error".into());
        this.open(vec![first.clone(), second.clone()], window, cx);
        assert_eq!(this.tree().unwrap().repo.root(), second);
        assert_eq!(this.error.as_deref(), Some("keep this error"));
        assert!(!this.busy);
        this.error = None;
    });

    let alias = first.join("sub");
    std::fs::create_dir(&alias).unwrap();
    std::fs::rename(first.join(".git"), first.join("saved-git")).unwrap();
    update(&mut window, |this, window, cx| this.open(vec![alias.join("..")], window, cx));
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert_eq!(this.tree().unwrap().repo.root(), first);
        assert_eq!(this.tabs.len(), 2);
        assert!(this.error.is_none());
    });
}

#[test]
fn switching_waits_for_the_in_flight_first_page() {
    let dir = tempdir().unwrap();
    let [target, active] = ["target", "active"].map(|name| repository(&dir.path().join(name)));
    let repo = Repository::open(&target).unwrap();
    let catalog = Catalog::load_initial(&repo, Default::default()).unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![target.clone(), active]);
    app.run_until_parked();

    let mut send = None;
    update(&mut window, |this, window, cx| {
        let (sender, load) = deferred(cx);
        send = Some(sender);
        let Project::Pending(page) = &mut this.tabs[0].project else { panic!() };
        *page = PendingPage::Loading(load);
        this.switch_tab(0, window, cx);
    });
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert!(this.busy);
        assert_eq!(this.active, 0);
        assert!(this.tree().is_none());
    });

    send.unwrap().send_blocking(Worktree::from_catalog(repo, catalog)).unwrap();
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert!(!this.busy);
        assert_eq!(this.tree().unwrap().repo.root(), target);
    });
}

#[test]
fn clicking_the_only_pending_ssh_tab_retries_loading() {
    let dir = tempdir().unwrap();
    let root = repository(&dir.path().join("repo"));
    let repo = Repository::open(&root).unwrap();
    let catalog = Catalog::load_initial(&repo, Default::default()).unwrap();
    let (app, mut window) = open_workspace(dir.path(), Vec::new());
    app.run_until_parked();

    let mut send = None;
    update(&mut window, |this, _, cx| {
        let (sender, load) = deferred::<Worktree>(cx);
        send = Some(sender);
        let location = ProjectLocation::Ssh { ssh: "ssh://lab/srv/repo".parse().unwrap() };
        this.push_tab(location, PendingPage::Loading(load));
        cx.notify();
    });
    window.draw();
    let tab = inspect(&window, |this, _| this.tab_scroll.bounds_for_item(0).unwrap());
    window.simulate_click(tab.center(), MouseButton::Left);
    inspect(&window, |this, _| assert!(this.busy));

    send.unwrap().send_blocking(Worktree::from_catalog(repo, catalog)).unwrap();
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert!(!this.busy);
        assert_eq!(this.tree().unwrap().repo.root(), root);
    });
}

#[test]
fn activation_reuses_preloaded_history_only_for_matching_refs() {
    for changed in [false, true] {
        let dir = tempdir().unwrap();
        let [target, active] = ["target", "active"].map(|name| repository(&dir.path().join(name)));
        commit_file(&target, "one\n", "first");
        let repo = Repository::open(&target).unwrap();
        let first_page = Catalog::load_initial(&repo, Default::default()).unwrap();
        assert_eq!(first_page.commit_count, None);
        let history =
            Catalog::load_with_status(&repo, Default::default(), None, Repository::status_paths)
                .unwrap();
        let commits = history.commits.clone();
        std::fs::write(target.join("dirty.txt"), "new\n").unwrap();
        let (app, mut window) = open_workspace(dir.path(), vec![target.clone(), active]);
        app.run_until_parked();

        let mut send = None;
        update(&mut window, |this, window, cx| {
            let (sender, load) = deferred(cx);
            send = Some(sender);
            let tab = &mut this.tabs[0];
            let Project::Pending(page) = &mut tab.project else { panic!() };
            *page = PendingPage::Ready(Box::new(Worktree::from_catalog(repo, first_page)));
            tab.history_preload = Some(load);
            this.switch_tab(0, window, cx);
        });
        app.run_until_parked();
        inspect(&window, |this, _| {
            let tree = this.tree().unwrap();
            assert!(!tree.catalog.history_loaded);
            assert!(tree.page == crate::workspace::Page::Working);
            assert_eq!(tree.file_count(), 1);
            assert_eq!(tree.file(0).0.path, std::path::Path::new("dirty.txt"));
            assert!(tree.file(0).0.stats.is_none());
        });

        if changed {
            commit_file(&target, "two\n", "second");
        }
        send.unwrap().send_blocking(history).unwrap();
        app.run_until_parked();
        inspect(&window, |this, _| {
            let catalog = &this.tree().unwrap().catalog;
            assert!(catalog.history_loaded);
            let count = if changed { 2 } else { 1 };
            assert_eq!(catalog.commits.len(), count);
            assert_eq!(catalog.commit_count, Some(count));
            assert_eq!(catalog.status.changes[0].file.stats.unwrap().additions, 1);
            assert_eq!(Arc::ptr_eq(&commits, &catalog.commits), !changed);
        });
    }
}
