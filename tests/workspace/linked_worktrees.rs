use gitui_rs::git::{WorktreeAction, WorktreeCheckout};
use gpui::{AppContext, MouseButton, Pixels, Point, TestAppWindow, point, px, rgb};
use gpui_component::{Root, WindowExt};

use super::{commit_file, fills, git, inspect, open_workspace, repository, update};

#[test]
fn worktree_rows_reuse_tabs_and_removal_refreshes_siblings_only_after_success() {
    let dir = tempfile::tempdir().unwrap();
    let main = repository(&dir.path().join("main"));
    commit_file(&main, "base\n", "base");
    let other = repository(&dir.path().join("other"));
    commit_file(&other, "other\n", "other");
    let repo = gitui_rs::git::Repository::open(&main).unwrap();
    let linked = dir.path().join("linked");
    repo.add_worktree(&linked, WorktreeCheckout::Detached("HEAD")).unwrap();
    let linked = linked.canonicalize().unwrap();
    let sibling = dir.path().join("sibling");
    repo.add_worktree(&sibling, WorktreeCheckout::Detached("HEAD")).unwrap();
    let sibling = sibling.canonicalize().unwrap();
    let (app, mut window) =
        open_workspace(dir.path(), vec![main.clone(), sibling.clone(), other.clone()]);
    app.run_until_parked();
    for index in 0..3 {
        update(&mut window, |this, window, cx| this.switch_tab(index, window, cx));
        app.run_until_parked();
    }
    update(&mut window, |this, window, cx| this.switch_tab(0, window, cx));
    app.run_until_parked();

    let choose = |window: &mut _, action| {
        update(window, |this, window, cx| {
            this.worktree_action(repo.clone(), linked.clone(), action, window, cx);
        });
        app.run_until_parked();
    };
    choose(&mut window, WorktreeAction::Open);
    inspect(&window, |this, _| {
        assert_eq!(this.tree().unwrap().repo.root(), linked);
        assert_eq!(this.tabs.len(), 4);
    });
    update(&mut window, |this, window, cx| this.switch_tab(0, window, cx));
    app.run_until_parked();
    choose(&mut window, WorktreeAction::Open);
    inspect(&window, |this, _| {
        assert_eq!(this.tree().unwrap().repo.root(), linked);
        assert_eq!(this.tabs.len(), 4);
    });
    update(&mut window, |this, window, cx| this.switch_tab(0, window, cx));
    app.run_until_parked();

    std::fs::write(linked.join("file.txt"), "edit\n").unwrap();
    choose(&mut window, WorktreeAction::Remove);
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Cancel");
    app.run_until_parked();
    assert!(linked.exists());
    choose(&mut window, WorktreeAction::Remove);
    app.simulate_prompt_answer("Remove");
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert_eq!(this.tabs.len(), 4);
        let tab = this.tab().unwrap();
        assert_eq!(tab.tree.catalog.worktrees.as_ref().unwrap().entries.len(), 3);
        assert!(!tab.failures.is_empty());
    });
    assert_eq!(std::fs::read_to_string(linked.join("file.txt")).unwrap(), "edit\n");

    git(&linked, &["restore", "file.txt"]);
    choose(&mut window, WorktreeAction::Lock);
    inspect(&window, |this, _| {
        for tab in this.tabs.iter().filter_map(|tab| tab.loaded()) {
            let list = tab.tree.catalog.worktrees.as_ref().unwrap();
            assert_eq!(
                list.entries.iter().any(|entry| entry.locked),
                tab.tree.repo.root() != other
            );
        }
    });
    choose(&mut window, WorktreeAction::Unlock);
    choose(&mut window, WorktreeAction::Remove);
    app.simulate_prompt_answer("Remove");
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert_eq!(this.tabs.len(), 3);
        for tab in this.tabs.iter().filter_map(|tab| tab.loaded()) {
            let entries = &tab.tree.catalog.worktrees.as_ref().unwrap().entries;
            assert_eq!(entries.len(), if tab.tree.repo.root() == other { 1 } else { 2 });
            assert!(!entries.iter().any(|entry| entry.locked));
        }
    });
    assert!(!linked.exists());
}

fn select(window: &mut TestAppWindow<Root>, query: &str) {
    window.draw();
    window.simulate_input(query);
    window.draw();
    window.simulate_keystroke("enter");
}

fn palette(window: &mut TestAppWindow<Root>, query: &str) {
    super::dispatch(window, crate::CommandPalette);
    select(window, query);
}

#[test]
fn palette_opens_repositories_without_a_tab_and_runs_view_commands() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, mut window) = open_workspace(dir.path(), Vec::new());
    app.run_until_parked();
    palette(&mut window, "open repository");
    app.run_until_parked();
    assert!(app.update(|cx| {
        cx.update_window(window.handle().into(), |_, window, cx| window.has_active_dialog(cx))
            .unwrap()
    }));
    window.simulate_keystroke("escape");
    let main = repository(&dir.path().join("main"));
    commit_file(&main, "base\n", "base");
    update(&mut window, |this, window, cx| this.open(vec![main], window, cx));
    app.run_until_parked();
    let before = inspect(&window, |this, _| this.settings.show_locations);
    palette(&mut window, "toggle locations");
    inspect(&window, |this, _| assert_ne!(this.settings.show_locations, before));
    palette(&mut window, "close repository tab");
    app.run_until_parked();
    inspect(&window, |this, _| assert!(this.tabs.is_empty()));
}

#[test]
fn palette_never_unlocks_a_worktree_when_searching_for_lock() {
    let dir = tempfile::tempdir().unwrap();
    let main = repository(&dir.path().join("main"));
    commit_file(&main, "base\n", "base");
    git(&main, &["worktree", "add", "--detach", "../locked"]);
    git(&main, &["worktree", "lock", "../locked"]);
    let (app, mut window) = open_workspace(dir.path(), vec![main]);
    app.run_until_parked();
    palette(&mut window, "lock");
    window.draw();
    window.simulate_keystroke("enter");
    app.run_until_parked();
    inspect(&window, |this, _| {
        let list = this.tree().unwrap().catalog.worktrees.as_ref().unwrap();
        assert!(list.entries[1].locked);
    });
}

#[test]
fn palette_moves_a_worktree_and_prunes_only_after_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let main = repository(&dir.path().join("main"));
    commit_file(&main, "base\n", "base");
    for path in ["../old", "../missing"] {
        git(&main, &["worktree", "add", "--detach", path]);
    }
    std::fs::remove_dir_all(dir.path().join("missing")).unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![main]);
    app.run_until_parked();
    palette(&mut window, "move worktree");
    select(&mut window, "old");
    assert!(app.did_prompt_for_new_path());
    let destination = dir.path().join("moved folder");
    app.simulate_new_path_selection(|_| Some(destination.clone()));
    app.run_until_parked();
    assert!(destination.join(".git").exists());
    for (answer, count) in [("Cancel", 3), ("Prune", 2)] {
        palette(&mut window, "prune");
        app.run_until_parked();
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer(answer);
        app.run_until_parked();
        inspect(&window, |this, _| {
            let list = this.tree().unwrap().catalog.worktrees.as_ref().unwrap();
            assert_eq!(list.entries.len(), count);
            assert!(list.entries.iter().any(|e| e.available && e.path.ends_with("moved folder")));
            let actions = crate::workspace::linked_worktrees::SectionAction::available(list);
            let labels: Vec<_> = actions.iter().map(|action| action.label()).collect();
            assert_eq!(labels.contains(&"Repair Worktree…"), count == 3);
            assert_eq!(labels.contains(&"Prune Worktrees…"), count == 3);
            assert_eq!(labels.contains(&"Restore Worktree Archive…"), count == 2);
            assert!(!labels.contains(&"Clean Expired Worktree Archives…"));
        });
    }
    for (answer, count) in [("Cancel", 2), ("Restore", 3)] {
        palette(&mut window, "restore worktree");
        select(&mut window, "missing");
        app.run_until_parked();
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer(answer);
        app.run_until_parked();
        inspect(&window, |this, _| {
            let list = this.tree().unwrap().catalog.worktrees.as_ref().unwrap();
            assert_eq!(list.entries.len(), count);
            assert_eq!(list.archives.is_empty(), count == 3);
        });
    }
    assert!(!dir.path().join("missing").exists());
}

#[cfg(unix)]
#[test]
fn expired_archive_cleanup_can_be_cancelled_without_touching_the_trash() {
    use std::{
        fs,
        time::{Duration, SystemTime},
    };

    let dir = tempfile::tempdir().unwrap();
    let main = repository(&dir.path().join("main"));
    commit_file(&main, "base\n", "base");
    git(&main, &["worktree", "add", "--detach", "../old"]);
    fs::remove_dir_all(dir.path().join("old")).unwrap();
    let repo = gitui_rs::git::Repository::open(&main).unwrap();
    repo.prune_worktrees(&repo.preview_worktree_prune().unwrap()).unwrap();
    let batch = fs::read_dir(main.join(".git"))
        .unwrap()
        .flatten()
        .find(|entry| entry.file_name().to_string_lossy().starts_with("gitui-pruned-"))
        .unwrap()
        .path();
    let old = SystemTime::now() - Duration::from_secs(31 * 86400);
    fs::File::open(batch).unwrap().set_modified(old).unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![main]);
    app.run_until_parked();
    palette(&mut window, "clean expired");
    app.run_until_parked();
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Cancel");
    app.run_until_parked();
    assert_eq!(repo.worktrees().unwrap().archives.len(), 1);
}

#[test]
fn worktree_palette_filters_commands_and_targets_and_confirms_removal() {
    let dir = tempfile::tempdir().unwrap();
    let main = repository(&dir.path().join("main"));
    commit_file(&main, "base\n", "base");
    git(&main, &["branch", "topic"]);
    let repo = gitui_rs::git::Repository::open(&main).unwrap();
    let (mut app, mut window) = open_workspace(dir.path(), vec![main.clone()]);
    app.run_until_parked();
    let shortcut =
        app.update(|cx| if cx.platform_info().is_mac() { "cmd-shift-p" } else { "ctrl-shift-p" });
    let run = |window: &mut TestAppWindow<Root>, command: &str, target: &str| {
        window.simulate_keystroke(shortcut);
        select(window, command);
        select(window, target);
        app.run_until_parked();
    };
    run(&mut window, "add", "../pear tree");
    let linked = dir.path().join("pear tree").canonicalize().unwrap();
    inspect(&window, |this, _| assert_eq!(this.tree().unwrap().repo.root(), linked));
    run(&mut window, "open worktree", "main");
    inspect(&window, |this, _| {
        assert_eq!(this.tree().unwrap().repo.root(), main);
        assert_eq!(this.tabs.len(), 2);
    });
    run(&mut window, "lock", "topic");
    assert!(repo.worktrees().unwrap().entries[1].locked);
    run(&mut window, "unlock", gitui_rs::external_path(&linked).to_str().unwrap());
    assert!(!repo.worktrees().unwrap().entries[1].locked);
    run(&mut window, "remove", "pear");
    assert!(app.has_pending_prompt());
    assert!(linked.exists());
    app.simulate_prompt_answer("Remove");
    app.run_until_parked();
    assert!(!linked.exists());
    inspect(&window, |this, _| assert_eq!(this.tabs.len(), 1));
}

fn worktree_header(window: &mut TestAppWindow<Root>, branches: usize) -> (Point<Pixels>, Pixels) {
    let pane = fills(window, rgb(0xe1e2e3).into())
        .into_iter()
        .max_by_key(|bounds| bounds.size.height)
        .unwrap();
    let top = pane.top() + px(37.5 + (branches + 3) as f32 * 19.);
    (point(pane.left() + px(18.), top), pane.right())
}

#[test]
fn linked_row_copies_the_folder_name_and_stale_rows_have_no_menu() {
    let dir = tempfile::tempdir().unwrap();
    let main = repository(&dir.path().join("main"));
    commit_file(&main, "base\n", "base");
    git(&main, &["worktree", "add", "--detach", "../pear tree"]);
    git(&main, &["worktree", "lock", "../pear tree"]);
    git(&main, &["worktree", "add", "--detach", "../stale"]);
    std::fs::remove_dir_all(dir.path().join("stale")).unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![main]);
    app.run_until_parked();
    let (header, _) = worktree_header(&mut window, 1);
    window.simulate_click(header, MouseButton::Left);
    let linked = header + point(px(0.), px(38.));
    window.simulate_click(linked, MouseButton::Right);
    window.simulate_keystrokes("down down down enter");
    assert_eq!(app.read_from_clipboard().unwrap().text().unwrap(), "pear tree");
    window.simulate_click(linked + point(px(0.), px(19.)), MouseButton::Right);
    assert!(fills(&mut window, rgb(0xfcfcfd).into()).is_empty());
    window.simulate_click(linked, MouseButton::Left);
    app.run_until_parked();
    let path = dir.path().join("pear tree").canonicalize().unwrap();
    inspect(&window, |this, _| assert_eq!(this.tree().unwrap().repo.root(), path));
}

#[test]
fn locations_adds_a_worktree_and_preserves_checkout_warnings() {
    let dir = tempfile::tempdir().unwrap();
    let main = repository(&dir.path().join("main"));
    commit_file(&main, "base\n", "base");
    git(&main, &["branch", "topic"]);
    #[cfg(unix)]
    {
        use std::{fs, os::unix::fs::PermissionsExt as _};

        let hooks = main.join(".git/hooks");
        fs::create_dir_all(&hooks).unwrap();
        git(&main, &["config", "core.hooksPath", hooks.to_str().unwrap()]);
        let hook = hooks.join("post-checkout");
        fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let (mut app, mut window) = open_workspace(dir.path(), vec![main]);
    app.run_until_parked();
    let (header, right) = worktree_header(&mut window, 2);
    let current = header + point(px(0.), px(19.));
    window.simulate_click(current, MouseButton::Right);
    assert!(fills(&mut window, rgb(0xfcfcfd).into()).is_empty());
    window.simulate_click(header, MouseButton::Left);
    window.simulate_click(current, MouseButton::Right);
    window.simulate_keystrokes("down enter");
    assert_eq!(app.read_from_clipboard().unwrap().text().unwrap(), "main");
    window.simulate_click(header, MouseButton::Right);
    assert_eq!(fills(&mut window, rgb(0xfcfcfd).into()).len(), 1);
    window.simulate_keystroke("escape");
    window.simulate_click(point(right - px(10.), header.y), MouseButton::Left);
    assert!(app.update(|cx| {
        cx.update_window(window.handle().into(), |_, window, cx| window.has_active_dialog(cx))
            .unwrap()
    }));
    window.draw();
    window.simulate_input("../linked tree");
    window.simulate_keystroke("enter");
    app.run_until_parked();
    let linked = dir.path().join("linked tree").canonicalize().unwrap();
    inspect(&window, |this, _| {
        assert_eq!(this.tabs.len(), 2);
        let tree = this.tree().unwrap();
        assert_eq!(tree.repo.root(), linked);
        assert_eq!(tree.catalog.status.branch, "topic");
        assert_eq!(tree.catalog.worktrees.as_ref().unwrap().entries.len(), 2);
        #[cfg(unix)]
        assert!(
            this.error.as_deref().unwrap().contains("Worktree created, but Git reported an error")
        );
    });
}
