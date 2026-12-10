use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};

use gitui_rs::{
    git::{
        Area, CommitMode, Repository, SyncAction,
        history::{
            CommitAction, HistoryEdit, HistoryOperation, RefScope, ResetMode, history_edits,
        },
    },
    patch::Preview,
    session::Session,
    settings::Settings,
    ui::ChangeSelection,
};
use gpui::{
    Action, App, AppContext, Bounds, Context, Entity, Focusable, Modifiers, MouseButton,
    MouseMoveEvent, Pixels, Point, TestApp, TestAppWindow, Window, point, px, rgb, size,
};
use gpui_component::{Root, WindowExt};
use tempfile::tempdir;

use super::{
    Catalog, FilePreview, Page, Workspace, WorkspaceWindow, Worktree,
    history::{HistoryRequest, HistoryTarget},
};
use crate::{CloseRepository, NextFile, OpenSettings, PreviousFile, Refresh};

#[test]
fn ssh_history_menu_keeps_read_actions_and_hides_mutations() {
    use HistoryRequest::{Commit, HideBranches, ShowBranches};

    for request in [Commit(CommitAction::Copy), HideBranches, ShowBranches] {
        assert!(request.allowed(false));
    }
    for action in [CommitAction::Checkout, CommitAction::Revert, CommitAction::CreateBranch] {
        let request = Commit(action);
        assert!(!request.allowed(false));
        assert!(request.allowed(true));
    }
}

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git").current_dir(path).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

pub(super) fn repository(path: &Path) -> PathBuf {
    fs::create_dir(path).unwrap();
    git(path, &["init", "-q", "-b", "main"]);
    git(path, &["config", "core.autocrlf", "false"]);
    git(path, &["config", "user.name", "Workspace Test"]);
    git(path, &["config", "user.email", "test@example.test"]);
    git(path, &["config", "commit.gpgsign", "false"]);
    git(path, &["config", "core.hooksPath", "/dev/null"]);
    path.canonicalize().unwrap()
}

pub(super) fn commit_file(repo: &Path, content: &str, message: &str) {
    fs::write(repo.join("file.txt"), content).unwrap();
    git(repo, &["add", "file.txt"]);
    git(repo, &["commit", "-qm", message]);
}

pub(super) fn open_workspace(config: &Path, paths: Vec<PathBuf>) -> (TestApp, TestAppWindow<Root>) {
    let mut app = TestApp::with_text_system_and_assets(
        Arc::new(gpui::NoopTextSystem::new()),
        Arc::new(gpui_kit_assets::Assets),
    );
    app.update(crate::init_ui);
    let window = app.open_window(|window, cx| {
        let view = cx.new(|cx| {
            Workspace::with_paths(
                paths,
                Some(config.join("settings.json")),
                Some(config.join("session.json")),
                window,
                cx,
            )
        });
        let view = cx.new(|_| WorkspaceWindow(view));
        Root::new(view, window, cx)
    });
    (app, window)
}

fn view(root: &Root, cx: &App) -> Entity<Workspace> {
    root.view().clone().downcast::<WorkspaceWindow>().unwrap().read(cx).0.clone()
}

pub(super) fn inspect<R>(window: &TestAppWindow<Root>, f: impl FnOnce(&Workspace, &App) -> R) -> R {
    window.read(|root, cx| f(view(root, cx).read(cx), cx))
}

pub(super) fn update(
    window: &mut TestAppWindow<Root>,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>),
) {
    window.update(|root, window, cx| view(root, cx).update(cx, |this, cx| f(this, window, cx)));
}

fn dispatch(window: &mut TestAppWindow<Root>, action: impl Action) {
    window.draw();
    window.update(|_, window, cx| window.dispatch_action(Box::new(action), cx));
}

#[test]
fn open_repository_shortcut_shows_the_chooser() {
    let config = tempdir().unwrap();
    let (mut app, mut window) = open_workspace(config.path(), Vec::new());
    app.run_until_parked();
    let shortcut = app.update(|cx| if cx.platform_info().is_mac() { "cmd-o" } else { "ctrl-o" });
    window.simulate_keystroke(shortcut);
    let shown = app.update(|cx| {
        cx.update_window(window.handle().into(), |_, window, cx| window.has_active_dialog(cx))
            .unwrap()
    });
    assert!(shown);
}

#[test]
fn launcher_ssh_request_opens_without_a_prompt() {
    let config = tempdir().unwrap();
    let (app, mut window) = open_workspace(config.path(), Vec::new());
    app.run_until_parked();

    let request = crate::open_request::OpenRequest::from_args(["ssh://host:0/repo".into()]);
    update(&mut window, |this, window, cx| this.open_ssh_urls(request.ssh, window, cx));
    app.run_until_parked();

    assert!(!app.has_pending_prompt());
    inspect(&window, |this, _| {
        assert!(!this.busy);
        assert!(this.pending_ssh.is_empty());
        assert_eq!(this.error.as_deref(), Some("Invalid SSH port."));
    });
}

#[test]
fn external_ssh_requests_require_separate_confirmation() {
    let config = tempdir().unwrap();
    let (app, mut window) = open_workspace(config.path(), Vec::new());
    app.run_until_parked();

    let request = crate::open_request::OpenRequest::from_urls(vec![
        "gitui://open-ssh?url=ssh%3A%2F%2F-invalid-host%2Frepo".into(),
        "gitui://open-ssh?url=ssh%3A%2F%2Fhost%3A0%2Frepo".into(),
    ]);
    update(&mut window, |this, window, cx| this.open_ssh_urls(request.ssh, window, cx));
    app.run_until_parked();
    assert!(app.has_pending_prompt());
    inspect(&window, |this, _| {
        assert!(this.busy);
        assert!(this.error.is_none());
        assert_eq!(this.pending_ssh.len(), 1);
    });

    app.simulate_prompt_answer("Cancel");
    app.run_until_parked();
    assert!(app.has_pending_prompt());
    inspect(&window, |this, _| assert!(this.error.is_none()));

    app.simulate_prompt_answer("Connect");
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert!(!this.busy);
        assert!(this.pending_ssh.is_empty());
        assert_eq!(this.error.as_deref(), Some("Invalid SSH port."));
    });
}

#[test]
fn timed_worktree_refresh_keeps_history_and_stops_when_cancelled() {
    let dir = tempdir().unwrap();
    let path = repository(&dir.path().join("repo"));
    commit_file(&path, "initial\n", "initial");
    let (app, mut window) = open_workspace(dir.path(), vec![path.clone()]);
    app.run_until_parked();
    let interval = Duration::from_secs(73);
    start_timed_refresh(&mut window, interval);
    commit_file(&path, "committed elsewhere\n", "external commit");
    fs::write(path.join("new.txt"), "change\n").unwrap();

    app.advance_clock(Duration::from_secs(72));
    app.run_until_parked();
    assert!(!inspect(&window, |this, _| this.tree().unwrap().catalog.status.has_changes()));
    app.advance_clock(Duration::from_secs(1));
    app.run_until_parked();
    inspect(&window, |this, _| {
        let catalog = &this.tree().unwrap().catalog;
        assert_eq!(catalog.status.changes[0].file.path, Path::new("new.txt"));
        assert_eq!(catalog.commits[0].subject, "initial");
    });

    update(&mut window, |this, _, _| {
        this.watch.take();
    });
    fs::remove_file(path.join("new.txt")).unwrap();
    app.advance_clock(interval);
    app.run_until_parked();
    assert!(inspect(&window, |this, _| this.tree().unwrap().catalog.status.has_changes()));
}

#[test]
fn timed_worktree_refresh_keeps_pending_previews_for_the_same_file() {
    let dir = tempdir().unwrap();
    let path = repository(&dir.path().join("repo"));
    let file = path.join("new.txt");
    fs::write(&file, "change\n").unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![path]);
    app.run_until_parked();
    let interval = Duration::from_secs(1);
    start_timed_refresh(&mut window, interval);
    update(&mut window, |this, _, cx| {
        let tab = this.tab_mut().unwrap();
        tab.tree.previews.expand(0);
        let preview = cx.spawn(async |_, _| std::future::pending::<()>().await);
        tab.preview_jobs.insert(0, preview);
    });

    fs::write(&file, "change\nmore changes\n").unwrap();
    app.advance_clock(interval);
    app.run_until_parked();
    inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        assert_eq!(tab.tree.catalog.status.changes[0].file.stats.unwrap().additions, 2);
        assert!(tab.preview_jobs.contains_key(&0));
    });

    fs::remove_file(file).unwrap();
    app.advance_clock(interval);
    app.run_until_parked();
    assert!(inspect(&window, |this, _| this.tab().unwrap().preview_jobs.is_empty()));
}

#[test]
fn timed_worktree_refresh_marks_failed_status_and_clears_it_on_recovery() {
    let dir = tempdir().unwrap();
    let path = repository(&dir.path().join("repo"));
    fs::write(path.join("change.txt"), "change\n").unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![path.clone()]);
    app.run_until_parked();
    let interval = Duration::from_secs(60);
    start_timed_refresh(&mut window, interval);

    let git_dir = path.join(".git");
    let unavailable = dir.path().join("saved-git-dir");
    fs::rename(&git_dir, &unavailable).unwrap();
    app.advance_clock(interval);
    app.run_until_parked();
    inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        assert!(tab.refresh_error.as_deref().unwrap().contains("last known state"));
        assert!(tab.tree.catalog.status.has_changes());
    });

    fs::rename(&unavailable, &git_dir).unwrap();
    app.advance_clock(interval);
    app.run_until_parked();
    assert!(inspect(&window, |this, _| this.tab().unwrap().refresh_error.is_none()));
}

fn start_timed_refresh(window: &mut TestAppWindow<Root>, interval: Duration) {
    update(window, |this, _, cx| {
        // Use a local worktree to exercise the SSH timer without a test server.
        let repo = this.tree().unwrap().repo.clone();
        this.watch = Some(cx.spawn(async move |workspace, cx| {
            super::watch::poll_worktree(workspace, cx, repo, interval).await.unwrap();
        }));
    });
}

fn assert_patch(window: &mut TestAppWindow<Root>, app: &TestApp, added: &str) {
    window.draw();
    app.run_until_parked();
    inspect(window, |this, _| {
        let tree = this.tree().unwrap();
        assert_eq!(tree.detail_file, Some(0));
        let Some(Preview::Ready(Ok(FilePreview::Text(patch)))) = tree.previews.get(0) else {
            panic!("selected file has no patch");
        };
        assert!(patch.text().lines().any(|line| line == added), "{}", patch.text());
    });
}

#[test]
fn renders_highlighted_replacements_in_both_diff_layouts() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    let file = repo.join("main.rs");
    fs::write(&file, "fn main() {\n\tprintln!(\"你好 old\");\n}\n").unwrap();
    git(&repo, &["add", "main.rs"]);
    git(&repo, &["commit", "-qm", "Add main"]);
    fs::write(&file, "fn main() {\n\tprintln!(\"你好 new\");\n}\n").unwrap();

    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    dispatch(&mut window, NextFile);
    assert_patch(&mut window, &app, "+\tprintln!(\"你好 new\");");
    inspect(&window, |this, _| {
        let Some(Preview::Ready(Ok(FilePreview::Text(patch)))) =
            this.tree().unwrap().previews.get(0)
        else {
            panic!("selected file has no patch");
        };
        assert!(!patch.tokens(2, true).is_empty());
        assert!(!patch.tokens(3, false).is_empty());
    });
    inspect(&window, |this, _| assert!(!this.tab().unwrap().split_diff));
    for split in [true, false] {
        update(&mut window, |this, _, cx| this.toggle_diff_layout(cx));
        window.draw();
        inspect(&window, |this, _| assert_eq!(this.tab().unwrap().split_diff, split));
    }
}

#[test]
fn review_editor_requires_worktree_line_numbers() {
    let dir = tempdir().unwrap();
    let root = repository(&dir.path().join("repo"));
    fs::write(root.join("deleted.txt"), "base\n").unwrap();
    git(&root, &["add", "deleted.txt"]);
    commit_file(&root, "base\n", "Base");
    fs::write(root.join("file.txt"), "staged\n").unwrap();
    git(&root, &["add", "file.txt"]);
    fs::write(root.join("file.txt"), "working\n").unwrap();
    fs::write(root.join("new.txt"), "untracked\n").unwrap();
    fs::remove_file(root.join("deleted.txt")).unwrap();

    let repo = Repository::open(&root).unwrap();
    let tree = Worktree::load(repo.clone(), Default::default()).unwrap();
    let changes = &tree.catalog.status.changes;
    for (path, area, expected) in [
        ("file.txt", Area::Working, Some(root.as_path())),
        ("new.txt", Area::Untracked, Some(root.as_path())),
        ("file.txt", Area::Staged, None),
        ("deleted.txt", Area::Working, None),
    ] {
        let change = changes
            .iter()
            .find(|change| change.area == area && change.file.path == Path::new(path))
            .unwrap();
        assert_eq!(tree.review_editor_root(Some(change)), expected);
    }

    let files = repo.commit_files(&tree.catalog.commits[0]).unwrap();
    let history = Worktree::new(repo, tree.catalog.clone(), Page::Commit(0), files);
    assert_eq!(history.review_editor_root(history.file(0).1), None);
}

#[test]
fn review_menu_copies_the_clicked_hunk_or_line_in_both_layouts() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "first\nold\nlast\n", "Base");
    fs::write(repo.join("file.txt"), "first\nnew\nlast\n").unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    dispatch(&mut window, NextFile);
    assert_patch(&mut window, &app, "+new");

    for split in [false, true] {
        if split {
            update(&mut window, |this, _, cx| this.toggle_diff_layout(cx));
        }
        // The hunk button offers the range, not a fictitious line; a code row offers both.
        for (color, expected) in [(0xc9d0d6, "file.txt:1-3"), (0xb8efbd, "file.txt:2")] {
            let row =
                fills(&mut window, rgb(color).into()).into_iter().max_by_key(|b| b.left()).unwrap();
            window.simulate_click(row.center(), MouseButton::Right);
            window.simulate_mouse_move(point(px(0.), px(0.)));
            window.simulate_keystrokes("up enter");
            app.run_until_parked();
            assert_eq!(
                app.read_from_clipboard().and_then(|item| item.text()).as_deref(),
                Some(expected),
                "split={split}"
            );
        }
    }
}

#[test]
fn renders_a_unicode_rename_in_the_list_and_focused_view() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "same content\n", "Add file");
    git(&repo, &["mv", "file.txt", "改名.txt"]);

    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    dispatch(&mut window, NextFile);
    assert_patch(&mut window, &app, "similarity index 100%");
}

#[test]
fn stages_and_commits_with_preview_navigation() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    fs::write(repo.join("file.txt"), "new content\n").unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![repo.clone()]);
    inspect(&window, |this, _| assert!(this.tree().unwrap().page == Page::Working));
    dispatch(&mut window, NextFile);
    assert_patch(&mut window, &app, "+new content");
    dispatch(&mut window, PreviousFile);
    inspect(&window, |this, _| assert_eq!(this.tree().unwrap().detail_file, None));

    update(&mut window, |this, window, cx| {
        let changes = this.tree().unwrap().catalog.status.changes.clone();
        assert_eq!(changes[0].area, Area::Untracked);
        this.change_index(changes, window, cx);
        assert!(this.toolbar_status().is_none());
        assert_eq!(this.tree().unwrap().catalog.status.changes[0].area, Area::Staged);
    });
    inspect(&window, |this, _| {
        let tree = this.tree().unwrap();
        assert_eq!(tree.catalog.status.changes[0].area, Area::Staged);
        assert!(tree.previews.is_expanded(0));
    });
    update(&mut window, |this, window, cx| {
        this.tab().unwrap().message.update(cx, |message, cx| {
            message.set_value("Add file", window, cx);
        });
        this.commit(CommitMode::Normal, window, cx);
    });
    assert_eq!(git(&repo, &["log", "-1", "--format=%s"]).trim(), "Add file");
    inspect(&window, |this, cx| {
        let tab = this.tab().unwrap();
        assert!(tab.message.read(cx).value().is_empty());
        assert!(!tab.tree.catalog.status.has_changes());
        assert!(tab.tree.page == Page::Commit(0));
    });
    dispatch(&mut window, NextFile);
    assert_patch(&mut window, &app, "+new content");
}

fn fills(window: &mut TestAppWindow<Root>, color: gpui::Hsla) -> Vec<Bounds<Pixels>> {
    window.draw();
    window.update(|_, window, _| {
        let scale = window.scale_factor();
        let mut bounds: Vec<_> = window
            .painted_quads()
            .iter()
            .filter(|quad| quad.background.as_solid() == Some(color))
            .map(|quad| quad.bounds.map(|value| px(f64::from(value) as f32 / scale)))
            .collect();
        bounds.sort_by_key(|item| (item.top(), item.left()));
        bounds.dedup();
        bounds
    })
}

#[test]
fn location_eyes_toggle_branches_without_collapsing_the_group() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "base\n", "base");
    git(&repo, &["switch", "-c", "topic"]);
    commit_file(&repo, "topic\n", "topic");
    git(&repo, &["switch", "main"]);
    git(&repo, &["update-ref", "refs/remotes/origin/main", "main"]);
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();
    let panel = fills(&mut window, rgb(0xe1e2e3).into())
        .into_iter()
        .max_by_key(|bounds| bounds.size.height)
        .unwrap();
    let group = point(panel.right() - px(10.), panel.top() + px(37.5));
    let topic = group + point(px(0.), px(38.));
    let shows_topic = |window: &TestAppWindow<Root>| {
        inspect(window, |this, _| {
            this.tree().unwrap().catalog.commits.iter().any(|commit| commit.subject == "topic")
        })
    };
    for (eye, shown) in [(topic, false), (topic, true), (group, false), (group, true)] {
        window.simulate_click(eye, MouseButton::Left);
        app.run_until_parked();
        assert_eq!(shows_topic(&window), shown);
        assert!(inspect(&window, |this, _| this.tab().unwrap().open_groups.contains("Branches")));
    }

    let origin = group + point(px(0.), px(76.));
    window.simulate_click(origin, MouseButton::Left);
    app.run_until_parked();
    inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        let catalog = &tab.tree.catalog;
        let remote = &catalog.locations[1];
        assert!(catalog.filter.is_hidden(remote, &remote.refs[0]));
        assert!(!tab.closed_remotes.contains("origin"));
    });
    window.simulate_click(point(panel.left() + px(18.), origin.y), MouseButton::Left);
    app.run_until_parked();
    assert!(inspect(&window, |this, _| this.tab().unwrap().closed_remotes.contains("origin")));
}

#[test]
fn clicking_tags_selects_and_scrolls_to_loaded_or_unloaded_commits() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "base\n", "base");
    git(&repo, &["tag", "-a", "v2", "-m", "release"]);
    for _ in 0..60 {
        git(&repo, &["commit", "--allow-empty", "-qm", "between"]);
    }
    commit_file(&repo, "current release\n", "current release");
    git(&repo, &["tag", "v1"]);
    for _ in 0..24 {
        git(&repo, &["commit", "--allow-empty", "-qm", "later"]);
    }

    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();
    let panel = fills(&mut window, rgb(0xe1e2e3).into())
        .into_iter()
        .max_by_key(|bounds| bounds.size.height)
        .unwrap();
    let tags = point(panel.left() + px(18.), panel.top() + px(37.5 + 3. * 19.));
    let head = inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        assert!(tab.open_groups.contains("Tags"));
        assert!(tab.history_scroll.bottom_item() < 25);
        assert!(!tab.tree.catalog.commits.iter().any(|commit| commit.subject == "base"));
        tab.tree.catalog.commits[0].id().to_owned()
    });

    let tag = tags + point(px(0.), px(19.));
    window.simulate_click(tag, MouseButton::Right);
    assert_eq!(fills(&mut window, rgb(0xfcfcfd).into()).len(), 1);
    window.simulate_keystroke("escape");

    for (row, subject, through) in [(2., "current release", None), (1., "base", Some("v2"))] {
        window.simulate_click(tags + point(px(0.), px(row * 19.)), MouseButton::Left);
        app.run_until_parked();
        window.draw();
        inspect(&window, |this, _| {
            let tab = this.tab().unwrap();
            let Page::Commit(index) = tab.tree.page else { panic!("tag was not selected") };
            let catalog = &tab.tree.catalog;
            assert_eq!(catalog.commits[index].subject, subject);
            assert_eq!(catalog.commits[0].id(), head);
            assert_eq!(catalog.filter.through_tag.as_deref(), through);
            assert!(tab.commit_selection.contains(index));
            assert!(tab.history_scroll.bounds_for_item(catalog.commits.len() + 1).is_none());
            let visible = tab.history_scroll.top_item()..=tab.history_scroll.bottom_item();
            assert!(visible.contains(&(index + 1)));
        });
    }
}

#[test]
fn restores_hidden_branches_per_repository() {
    let dir = tempdir().unwrap();
    let first = repository(&dir.path().join("first"));
    let second = repository(&dir.path().join("second"));
    for repo in [&first, &second] {
        commit_file(repo, "base\n", "base");
        git(repo, &["switch", "-c", "topic"]);
        commit_file(repo, "topic\n", "topic");
        git(repo, &["switch", "main"]);
    }

    {
        let (app, mut window) = open_workspace(dir.path(), vec![second.clone(), first.clone()]);
        update(&mut window, |this, window, cx| {
            assert_eq!(this.tree().unwrap().repo.root(), first);
            this.toggle_location("Branches", &RefScope::Branch("topic".into()), window, cx);
        });
        app.run_until_parked();
    }

    let (app, mut window) = open_workspace(dir.path(), Vec::new());
    inspect(&window, |this, _| {
        assert_eq!(this.tabs.len(), 2);
        assert!(this.tabs[0].loaded().is_none());
        let tree = this.tree().unwrap();
        assert_eq!(tree.repo.root(), first);
        assert!(tree.catalog.filter.has_hidden());
        assert!(!tree.catalog.commits.iter().any(|commit| commit.subject == "topic"));
    });
    update(&mut window, |this, window, cx| this.switch_tab(0, window, cx));
    app.run_until_parked();
    inspect(&window, |this, _| {
        let tree = this.tree().unwrap();
        assert_eq!(tree.repo.root(), second);
        assert!(!tree.catalog.filter.has_hidden());
        assert!(tree.catalog.commits.iter().any(|commit| commit.subject == "topic"));
    });
    update(&mut window, |this, window, cx| {
        this.switch_tab(1, window, cx);
        this.history_filter(window, cx, |filter| filter.show_all());
    });
    app.run_until_parked();
    assert!(Settings::load(&dir.path().join("settings.json")).unwrap().hidden_branches.is_empty());
}

#[test]
fn highlights_the_file_row_and_only_the_button_under_the_pointer() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    for name in ["first.txt", "second.txt"] {
        fs::write(repo.join(name), "untracked\n").unwrap();
    }
    let (_app, mut window) = open_workspace(dir.path(), vec![repo]);
    let row_color = rgb(0xdde1e4);
    let highlight = row_color.blend(rgb(0xffffff).opacity(0.5));
    let button_color = gpui::Hsla::from(rgb(0xaabfd0));
    let [first, second] = fills(&mut window, row_color.into()).try_into().unwrap();
    let buttons = fills(&mut window, button_color);
    let delete = buttons
        .iter()
        .filter(|button| first.contains(&button.center()))
        .min_by_key(|button| button.left())
        .copied()
        .unwrap();
    let row_edge = point(first.left() + px(2.), first.center().y);
    window.simulate_mouse_move(row_edge);
    assert_eq!(fills(&mut window, highlight.into()), [first]);
    assert_eq!(fills(&mut window, row_color.into()), [second]);
    assert_eq!(fills(&mut window, button_color), buttons);

    window.simulate_mouse_move(delete.center());
    let hover = gpui::Hsla { s: button_color.s * 0.8, l: button_color.l * 0.95, ..button_color };
    assert_eq!(fills(&mut window, hover), [delete]);
    let other_buttons: Vec<_> =
        buttons.iter().copied().filter(|bounds| *bounds != delete).collect();
    assert_eq!(fills(&mut window, button_color), other_buttons);
    assert_eq!(fills(&mut window, highlight.into()), [first]);
    window.simulate_mouse_down(delete.center(), MouseButton::Left);
    assert_eq!(fills(&mut window, button_color), buttons);

    let outside = point(px(0.), px(0.));
    window.simulate_mouse_up(outside, MouseButton::Left);
    window.simulate_click(row_edge, MouseButton::Left);
    window.simulate_mouse_move(outside);
    assert_eq!(fills(&mut window, highlight.into()), [first]);
    assert_eq!(fills(&mut window, button_color), buttons);
}

#[test]
fn refresh_and_discard_keep_the_staged_version() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    let file = repo.join("file.txt");
    commit_file(&repo, "committed\n", "Initial file");
    let (_, mut window) = open_workspace(dir.path(), vec![repo.clone()]);

    fs::write(&file, "staged\n").unwrap();
    git(&repo, &["add", "file.txt"]);
    fs::write(&file, "unsaved changes\n").unwrap();
    dispatch(&mut window, Refresh);
    let unstaged = inspect(&window, |this, _| {
        let tree = this.tree().unwrap();
        assert!(tree.page == Page::Working);
        let index = tree.catalog.status.changes.iter().position(|c| c.area == Area::Working);
        ChangeSelection::File(index.unwrap())
    });
    update(&mut window, |this, window, cx| this.press_removal(unstaged, window, cx));
    assert_eq!(fs::read_to_string(&file).unwrap(), "unsaved changes\n");
    update(&mut window, |this, window, cx| this.press_removal(unstaged, window, cx));
    assert_eq!(fs::read_to_string(&file).unwrap(), "staged\n");
    assert_eq!(git(&repo, &["show", ":file.txt"]), "staged\n");
    inspect(&window, |this, _| {
        let changes = &this.tree().unwrap().catalog.status.changes;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].area, Area::Staged);
    });
}

fn open_older_commit_menu(window: &mut TestAppWindow<Root>) {
    update(window, |this, window, cx| this.navigate(Page::Commit(1), window, cx));
    let [row] = fills(window, rgb(0xc8dff1).into()).try_into().unwrap();
    window.simulate_click(row.center(), MouseButton::Right);
    window.simulate_mouse_move(point(px(0.), px(0.)));
}

#[test]
fn tagged_commit_menu_copies_both_the_tag_and_the_commit() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "first\n", "First commit");
    let commit = git(&repo, &["rev-parse", "HEAD"]);
    commit_file(&repo, "second\n", "Second commit");
    let (app, mut window) = open_workspace(dir.path(), vec![repo.clone()]);
    app.run_until_parked();

    let copied = || app.read_from_clipboard().and_then(|item| item.text()).unwrap();
    let copy_fourth = "down down down down enter";
    open_older_commit_menu(&mut window);
    window.simulate_keystrokes(copy_fourth);
    app.run_until_parked();
    assert_eq!(copied(), commit.trim());

    git(&repo, &["tag", "v1", "HEAD^"]);
    dispatch(&mut window, Refresh);
    app.run_until_parked();
    open_older_commit_menu(&mut window);
    window.simulate_keystrokes(copy_fourth);
    app.run_until_parked();
    assert_eq!(copied(), "v1");

    open_older_commit_menu(&mut window);
    window.simulate_keystrokes("down down down down down down down down enter");
    app.run_until_parked();
    assert_eq!(copied(), commit.trim());
}

#[test]
fn multiple_tags_get_submenus_but_batch_commit_menus_omit_tags() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "base\n", "Base");
    commit_file(&repo, "tagged\n", "Tagged");
    git(&repo, &["tag", "v1"]);
    git(&repo, &["tag", "v2"]);
    commit_file(&repo, "head\n", "HEAD");
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();

    open_older_commit_menu(&mut window);
    window.simulate_keystrokes("down right down down down enter");
    app.run_until_parked();
    assert_eq!(app.read_from_clipboard().unwrap().text().unwrap(), "v2");

    update(&mut window, |this, window, cx| {
        this.select_history(Page::Commit(1), Modifiers::default(), window, cx);
        this.select_history(Page::Commit(0), Modifiers::shift(), window, cx);
    });
    window.draw();
    let row =
        inspect(&window, |this, _| this.tab().unwrap().history_scroll.bounds_for_item(2).unwrap());
    window.simulate_click(row.center(), MouseButton::Right);
    let [surface] = fills(&mut window, rgb(0xfcfcfd).into()).try_into().unwrap();
    assert!(surface.size.height < px(60.));
}

#[test]
fn commit_menu_highlights_the_parent_and_submenu_in_blue() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "first\n", "First commit");
    commit_file(&repo, "second\n", "Second commit");
    let (_app, mut window) = open_workspace(dir.path(), vec![repo]);
    open_older_commit_menu(&mut window);

    let blue = rgb(0x006bd6).into();
    let surface = rgb(0xfcfcfd).into();
    assert_eq!(fills(&mut window, surface).len(), 1);
    window.simulate_keystrokes("down down down down down down down");
    let [parent] = fills(&mut window, blue).try_into().unwrap();
    let [_, submenu] = fills(&mut window, surface).try_into().unwrap();
    assert!(submenu.size.width < px(280.));
    window.simulate_keystroke("right");
    let selected = fills(&mut window, blue);
    assert!(selected.contains(&parent));
    let child = selected.iter().find(|bounds| **bounds != parent).unwrap();
    assert!(submenu.contains(&child.center()));
    let next = child.center() + point(px(0.), child.size.height + px(2.));
    window.simulate_mouse_move(next);
    let hovered = fills(&mut window, blue);
    assert!(hovered.contains(&parent));
    assert!(!hovered.contains(child));
    assert!(hovered.iter().any(|bounds| bounds.contains(&next)));
}

#[test]
fn only_the_ci_badge_opens_the_compact_refresh_menu() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "first\n", "First commit");
    let id = git(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    commit_file(&repo, "second\n", "Second commit");
    let (_app, mut window) = open_workspace(dir.path(), vec![repo]);
    let mut refresh = None;
    update(&mut window, |this, window, cx| {
        this.navigate(Page::Commit(1), window, cx);
        refresh = Some(this.tab_mut().unwrap().ci.seed_refresh_menu(&id));
        cx.notify();
    });
    let refresh = refresh.unwrap();
    let surface = rgb(0xfcfcfd).into();
    let [row] = fills(&mut window, rgb(0xc8dff1).into()).try_into().unwrap();
    window.simulate_click(row.center(), MouseButton::Right);
    let [row_menu] = fills(&mut window, surface).try_into().unwrap();
    window.simulate_keystroke("escape");
    assert!(refresh.is_empty());

    let badge = (1..32)
        .find_map(|step| {
            let position = point(row.right() - px(step as f32 * 4.), row.bottom() - px(10.));
            window.simulate_mouse_move(position);
            fills(&mut window, rgb(0xe6eaee).into()).into_iter().next()
        })
        .unwrap();
    window.simulate_click(badge.center(), MouseButton::Right);
    let [menu] = fills(&mut window, surface).try_into().unwrap();
    assert!(menu.size.width < row_menu.size.width);
    window.simulate_keystrokes("down enter");
    assert_eq!(refresh.try_recv().unwrap(), id);
    assert!(refresh.is_empty());
}

#[test]
fn dirty_worktree_allows_selecting_only_reword_in_the_edit_submenu() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "first\n", "First commit");
    commit_file(&repo, "second\n", "Second commit");
    fs::write(repo.join("file.txt"), "dirty\n").unwrap();
    let (_app, mut window) = open_workspace(dir.path(), vec![repo]);
    open_older_commit_menu(&mut window);

    let surface = rgb(0xfcfcfd).into();
    assert_eq!(fills(&mut window, surface).len(), 1);
    window.simulate_keystrokes("down down down down down down");
    assert_eq!(fills(&mut window, surface).len(), 2);
    window.simulate_keystroke("right");
    let blue = rgb(0x006bd6).into();
    let selected = fills(&mut window, blue);
    assert_eq!(selected.len(), 2);
    window.simulate_keystroke("down");
    assert_eq!(fills(&mut window, blue), selected);
}

fn push_fixture(dir: &Path) -> (PathBuf, PathBuf) {
    let repo = repository(&dir.join("repo"));
    let remote = dir.join("remote");
    git(dir, &["init", "--bare", remote.to_str().unwrap()]);
    git(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
    commit_file(&repo, "initial", "Initial");
    git(&repo, &["push", "-u", "origin", "main"]);
    (repo, remote)
}

#[test]
fn push_menu_retains_selection_and_esc_dismisses_it() {
    let dir = tempdir().unwrap();
    let (repo, _) = push_fixture(dir.path());
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    let trigger = fills(&mut window, rgb(0xdce1e5).into())
        .into_iter()
        .filter(|bounds| bounds.size.width == px(19.))
        .max_by_key(|bounds| bounds.right())
        .expect("push options button")
        .center();
    let blue = rgb(0x006bd6).into();
    let surface = rgb(0xfcfcfd).into();
    window.simulate_click(trigger, MouseButton::Left);
    let [first] = fills(&mut window, blue).try_into().unwrap();
    let next = first.center() + point(px(0.), first.size.height + px(2.));
    window.simulate_mouse_move(next);
    let [hovered] = fills(&mut window, blue).try_into().unwrap();
    assert!(hovered.contains(&next));
    assert_ne!(first, hovered);

    window.simulate_mouse_move(point(px(0.), px(0.)));
    assert_eq!(fills(&mut window, blue), [hovered]);
    window.simulate_keystroke("down");
    let [selected] = fills(&mut window, blue).try_into().unwrap();
    assert!(selected.top() > hovered.top());
    window.simulate_keystroke("escape");
    assert!(fills(&mut window, surface).is_empty());
    assert!(!app.has_pending_prompt());

    window.simulate_click(trigger, MouseButton::Left);
    assert_eq!(fills(&mut window, blue), [first]);
    window.simulate_keystrokes("down enter");
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Cancel");
    app.run_until_parked();

    window.simulate_click(trigger, MouseButton::Left);
    window.draw();
    window.simulate_click(next, MouseButton::Left);
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Cancel");
}

#[test]
fn push_keeps_commit_navigation_and_tab_switching_available() {
    let dir = tempdir().unwrap();
    let (repo, remote) = push_fixture(dir.path());
    let other = repository(&dir.path().join("other"));
    commit_file(&repo, "updated", "Update");
    let (app, mut window) = open_workspace(dir.path(), vec![other.clone(), repo.clone()]);
    update(&mut window, |this, window, cx| this.switch_tab(0, window, cx));
    app.run_until_parked();
    update(&mut window, |this, window, cx| this.switch_tab(1, window, cx));

    update(&mut window, |this, window, cx| {
        this.sync(SyncAction::Push, window, cx);
        assert!(this.push_in_progress());
        assert!(!this.sync_available());
        this.sync(SyncAction::ForcePush, window, cx);
        this.navigate(Page::Commit(1), window, cx);
        assert!(this.tree().unwrap().page == Page::Commit(1));

        this.switch_tab(0, window, cx);
        assert_eq!(this.tree().unwrap().repo.root(), other);
        assert!(this.sync_available());
        this.switch_tab(1, window, cx);
        assert!(this.push_in_progress());
    });

    assert!(!app.has_pending_prompt());
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert!(this.sync_available());
        assert_eq!(this.sync_status, Some("Push complete"));
        assert!(this.tree().unwrap().page == Page::Commit(1));
    });
    assert_eq!(git(&remote, &["rev-parse", "refs/heads/main"]), git(&repo, &["rev-parse", "HEAD"]));
}

#[test]
fn push_failure_focuses_the_message_and_escape_keeps_its_history() {
    let dir = tempdir().unwrap();
    let (repo, remote) = push_fixture(dir.path());
    fs::remove_dir_all(remote).unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);

    update(&mut window, |this, window, cx| this.sync(SyncAction::Push, window, cx));
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert!(this.sync_available());
        assert!(this.error_panel == Some(super::ErrorPanel::Live));
        let failure = &this.tab().unwrap().failures[0];
        assert_eq!(failure.command.label(), "git push");
        assert!(!failure.output.is_empty());
    });
    window.draw();
    window.simulate_mouse_move(point(px(0.), px(0.)));
    update(&mut window, |this, window, cx| {
        assert!(this.error_focus.is_focused(window));
        this.tab().unwrap().message.focus_handle(cx).focus(window, cx);
    });
    let panel = fills(&mut window, rgb(0xffdf83).into()).pop().unwrap();
    window.simulate_mouse_move(panel.center());
    update(&mut window, |this, window, cx| {
        assert!(this.tab().unwrap().message.focus_handle(cx).is_focused(window));
    });
    window.simulate_click(panel.center(), MouseButton::Left);
    update(&mut window, |this, window, _| assert!(this.error_focus.is_focused(window)));
    window.simulate_keystroke("escape");
    assert!(inspect(&window, |this, _| this.error_panel.is_none()));
    let field = fills(&mut window, rgb(0xdce1e5).into())
        .into_iter()
        .find(|bounds| bounds.size.height == px(26.) && bounds.size.width > px(150.))
        .unwrap();
    window.simulate_click(point(field.left() + px(20.), field.center().y), MouseButton::Left);
    assert!(inspect(&window, |this, _| this.error_panel == Some(super::ErrorPanel::History(0))));
    window.simulate_keystroke("escape");
    assert!(inspect(&window, |this, _| this.error_panel.is_none()));
}

#[test]
fn background_push_error_stays_with_its_tab() {
    let dir = tempdir().unwrap();
    let other = repository(&dir.path().join("other"));
    let (repo, remote) = push_fixture(dir.path());
    fs::remove_dir_all(remote).unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![other, repo]);
    update(&mut window, |this, window, cx| {
        this.sync(SyncAction::Push, window, cx);
        this.switch_tab(0, window, cx);
    });
    app.run_until_parked();
    update(&mut window, |this, window, cx| {
        assert!(this.tab().unwrap().failures.is_empty());
        assert!(this.error.is_none() && this.error_panel.is_none());
        this.switch_tab(1, window, cx);
        assert_eq!(this.tab().unwrap().failures.len(), 1);
        this.show_error_panel(Some(super::ErrorPanel::History(0)), window, cx);
        this.switch_tab(0, window, cx);
        assert!(this.error_panel.is_none());
    });
}

#[test]
fn force_push_waits_for_confirmation() {
    let dir = tempdir().unwrap();
    let (repo, remote) = push_fixture(dir.path());
    let remote_tip = || git(&remote, &["rev-parse", "refs/heads/main"]);
    let before = remote_tip();
    git(&repo, &["commit", "--amend", "-m", "Rewritten"]);
    let (app, mut window) = open_workspace(dir.path(), vec![repo.clone()]);

    for action in [SyncAction::ForcePush, SyncAction::ForcePushWithLease] {
        update(&mut window, |this, window, cx| this.sync(action, window, cx));
        assert!(app.has_pending_prompt());
        assert_eq!(remote_tip(), before);
        app.simulate_prompt_answer("Cancel");
        app.run_until_parked();
        assert_eq!(remote_tip(), before);
    }
    update(&mut window, |this, window, cx| this.sync(SyncAction::ForcePushWithLease, window, cx));
    app.simulate_prompt_answer("push --force-with-lease");
    app.run_until_parked();
    assert_eq!(remote_tip(), git(&repo, &["rev-parse", "HEAD"]));
}

#[test]
fn history_reset_cancels_or_returns_to_the_selected_commit() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    let file = repo.join("file.txt");
    commit_file(&repo, "first\n", "First commit");
    let first = git(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    commit_file(&repo, "second\n", "Second commit");
    let (app, mut window) = open_workspace(dir.path(), vec![repo.clone()]);
    let request_reset = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        let tree = this.tree().unwrap();
        let index = tree.catalog.commits.iter().position(|commit| commit.id() == first).unwrap();
        let target =
            HistoryTarget { repo: tree.repo.clone(), catalog: tree.catalog.clone(), index };
        this.navigate(Page::Commit(index), window, cx);
        this.history_request(
            target,
            HistoryRequest::Commit(CommitAction::Reset(ResetMode::Hard)),
            window,
            cx,
        );
    };
    update(&mut window, request_reset);
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Cancel");
    app.run_until_parked();
    assert_eq!(fs::read_to_string(&file).unwrap(), "second\n");

    update(&mut window, request_reset);
    app.simulate_prompt_answer("Reset");
    app.run_until_parked();
    assert_eq!(fs::read_to_string(&file).unwrap(), "first\n");
    inspect(&window, |this, _| {
        let tree = this.tree().unwrap();
        assert!(this.error.is_none(), "{:?}", this.error);
        assert_eq!(tree.catalog.head.as_deref(), Some(first.as_str()));
        assert!(tree.page == Page::Commit(0));
    });
}

#[test]
fn toggling_branch_history_reuses_the_worktree_and_selected_commit() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "base\n", "base");
    git(&repo, &["switch", "-c", "topic"]);
    commit_file(&repo, "topic\n", "topic");
    git(&repo, &["switch", "main"]);
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();
    let (before, files) = inspect(&window, |this, _| {
        let tree = this.tree().unwrap();
        (tree.catalog.clone(), tree.commit_files.clone())
    });

    for visible in [false, true] {
        update(&mut window, |this, window, cx| {
            this.toggle_location("Branches", &RefScope::Branch("topic".into()), window, cx);
        });
        app.run_until_parked();
        inspect(&window, |this, _| {
            assert!(this.error.is_none(), "{:?}", this.error);
            let tree = this.tree().unwrap();
            let catalog = &tree.catalog;
            assert!(Arc::ptr_eq(&catalog.status, &before.status));
            assert!(Arc::ptr_eq(&catalog.locations, &before.locations));
            assert!(Arc::ptr_eq(&tree.commit_files, &files));
            assert!(tree.page == Page::Commit(catalog.graph.head.unwrap()));
            assert_eq!(catalog.commits.iter().any(|commit| commit.subject == "topic"), visible);
        });
    }
}

#[test]
fn commit_history_supports_range_selection_and_command_click() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    for content in ["first", "second", "third", "fourth"] {
        commit_file(&repo, content, content);
    }
    let (_app, mut window) = open_workspace(dir.path(), vec![repo]);
    update(&mut window, |this, window, cx| {
        this.select_history(Page::Commit(1), Modifiers::default(), window, cx);
        this.select_history(Page::Commit(3), Modifiers::shift(), window, cx);
    });
    inspect(&window, |this, _| {
        let selection = &this.tab().unwrap().commit_selection;
        assert_eq!(selection.for_menu(2), [1, 2, 3]);
        assert_eq!(selection.for_menu(0), [0]);
    });
    update(&mut window, |this, window, cx| {
        this.select_history(Page::Commit(2), Modifiers::secondary_key(cx), window, cx);
    });
    inspect(&window, |this, _| {
        assert_eq!(this.tab().unwrap().commit_selection.for_menu(1), [1, 3])
    });
    update(&mut window, |this, window, cx| {
        this.select_history(Page::Commit(0), Modifiers::default(), window, cx);
    });
    inspect(&window, |this, _| assert!(!this.tab().unwrap().commit_selection.contains(1)));
}

#[test]
fn history_edit_contents_can_continue_in_the_working_view() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "before\n", "Commit to edit");
    let (app, mut window) = open_workspace(dir.path(), vec![repo.clone()]);
    update(&mut window, |this, window, cx| {
        let tree = this.tree().unwrap();
        let catalog = &tree.catalog;
        let plan = history_edits(
            &catalog.commits,
            catalog.head.as_deref(),
            &catalog.ancestors,
            &catalog.status,
            catalog.operation,
            &[0],
        )
        .into_iter()
        .find(|plan| plan.action() == HistoryEdit::Contents)
        .unwrap();
        let target = HistoryTarget { repo: tree.repo.clone(), catalog: catalog.clone(), index: 0 };
        this.history_request(target, HistoryRequest::Edit(plan), window, cx);
    });
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Rewrite History");
    app.run_until_parked();
    inspect(&window, |this, _| {
        let tree = this.tree().unwrap();
        assert!(this.error.is_none(), "{:?}", this.error);
        assert!(tree.page == Page::Working);
        assert_eq!(tree.catalog.operation, Some(HistoryOperation::Rebase));
    });
    fs::write(repo.join("file.txt"), "after\n").unwrap();
    git(&repo, &["add", "file.txt"]);
    update(&mut window, |this, window, cx| this.rebase_control(false, window, cx));
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert!(this.error.is_none(), "{:?}", this.error);
        assert_eq!(this.tree().unwrap().catalog.operation, None);
    });
    assert_eq!(git(&repo, &["show", "HEAD:file.txt"]), "after\n");
}

#[test]
fn restores_tabs_and_only_closes_a_draft_after_confirmation() {
    let dir = tempdir().unwrap();
    let first = repository(&dir.path().join("first"));
    let second = repository(&dir.path().join("second"));
    let session = dir.path().join("session.json");
    Session { projects: vec![first.clone(), second.clone()], active: Some(first.clone()) }
        .save(&session)
        .unwrap();
    let (app, mut window) = open_workspace(dir.path(), Vec::new());
    inspect(&window, |this, _| {
        assert_eq!(this.tabs.len(), 2);
        assert_eq!(this.tree().unwrap().repo.root(), first);
        assert!(this.tabs[1].loaded().is_none());
    });
    update(&mut window, |this, window, cx| this.open(vec![second.clone()], window, cx));
    inspect(&window, |this, _| {
        assert_eq!(this.tabs.len(), 2);
        assert_eq!(this.tree().unwrap().repo.root(), second);
    });
    update(&mut window, |this, window, cx| {
        this.tab().unwrap().message.update(cx, |message, cx| {
            message.set_value("Uncommitted draft", window, cx);
        });
        this.focus.focus(window, cx);
    });

    dispatch(&mut window, CloseRepository);
    app.simulate_prompt_answer("Keep Tab");
    app.run_until_parked();
    inspect(&window, |this, cx| {
        assert_eq!(this.tabs.len(), 2);
        assert_eq!(this.tab().unwrap().message.read(cx).value(), "Uncommitted draft");
    });
    dispatch(&mut window, CloseRepository);
    app.simulate_prompt_answer("Discard Draft");
    app.run_until_parked();
    assert_eq!(
        Session::load(&session).unwrap(),
        Session { projects: vec![first.clone()], active: Some(first) }
    );
}

#[test]
fn preloaded_tab_switches_immediately_and_keeps_its_width() {
    let dir = tempdir().unwrap();
    let [dirty, clean] = ["dirty", "clean"].map(|name| repository(&dir.path().join(name)));
    commit_file(&dirty, "one\n", "first");
    commit_file(&dirty, "two\n", "second");
    let untracked = dirty.join("new.txt");
    fs::write(&untracked, "new").unwrap();
    Session { projects: vec![dirty.clone(), clean.clone()], active: Some(clean) }
        .save(&dir.path().join("session.json"))
        .unwrap();
    let (app, mut window) = open_workspace(dir.path(), Vec::new());
    app.run_until_parked();
    inspect(&window, |this, _| assert!(this.tabs[0].loaded().is_none()));
    let dot_color = rgb(0xa4762a).into();
    let [dot] = fills(&mut window, dot_color).try_into().unwrap();
    assert!(tab_bounds(&window, 0).contains(&dot.center()));
    let widths = [0, 1].map(|index| tab_bounds(&window, index).size.width);

    fs::remove_file(untracked).unwrap();
    update(&mut window, |this, window, cx| {
        this.switch_tab(0, window, cx);
        assert!(!this.busy);
        let tree = this.tree().unwrap();
        assert_eq!(tree.repo.root(), dirty);
        assert!(tree.catalog.history_loaded);
        assert_eq!(tree.catalog.commits.len(), 2);
    });
    app.run_until_parked();
    assert!(fills(&mut window, dot_color).is_empty());
    assert_eq!([0, 1].map(|index| tab_bounds(&window, index).size.width), widths);
}

#[test]
fn restore_defers_missing_tabs_and_loads_the_neighbor_on_close() {
    let dir = tempdir().unwrap();
    let [first, second] = ["first", "second"].map(|name| repository(&dir.path().join(name)));
    let missing = dir.path().join("missing");
    let session = dir.path().join("session.json");
    Session {
        projects: vec![first.clone(), missing.clone(), second.clone()],
        active: Some(first.clone()),
    }
    .save(&session)
    .unwrap();
    let (app, mut window) = open_workspace(dir.path(), Vec::new());
    inspect(&window, |this, _| {
        assert_eq!(this.tree().unwrap().repo.root(), first);
        assert!(this.error.is_none());
        assert!(this.tabs[1..].iter().all(|tab| tab.loaded().is_none()));
    });

    update(&mut window, |this, window, cx| {
        this.switch_tab(1, window, cx);
        assert_eq!(this.active, 1);
        assert!(this.busy);
        assert!(this.tree().is_none());
    });
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert_eq!(this.tree().unwrap().repo.root(), first);
        assert!(this.error.as_ref().unwrap().contains("missing"));
    });
    update(&mut window, |this, window, cx| {
        this.close_tab(1, window, cx);
        this.close_tab(0, window, cx);
    });
    app.run_until_parked();
    inspect(&window, |this, _| assert_eq!(this.tree().unwrap().repo.root(), second));
    assert_eq!(
        Session::load(&session).unwrap(),
        Session { projects: vec![second.clone()], active: Some(second) },
    );
}

#[test]
fn first_page_honors_global_gitignore() {
    const TEST_REPO: &str = "GITUI_TEST_GLOBAL_IGNORE_REPO";
    if let Some(path) = std::env::var_os(TEST_REPO) {
        let repo = Repository::open(Path::new(&path)).unwrap();
        let initial = Catalog::load_initial(&repo, Default::default()).unwrap();
        assert!(initial.status_pending);
        assert!(initial.status.changes.is_empty());

        let config = tempdir().unwrap();
        let (app, window) = open_workspace(config.path(), vec![repo.root().to_owned()]);
        app.run_until_parked();
        inspect(&window, |this, _| {
            let catalog = &this.tree().unwrap().catalog;
            assert!(!catalog.status_pending);
            assert_eq!(catalog.status.changes.len(), 1);
            assert_eq!(catalog.status.changes[0].file.path, Path::new("visible.txt"));
        });
        return;
    }

    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    let config = dir.path().join(".config");
    fs::create_dir_all(config.join("git")).unwrap();
    fs::write(config.join("git/ignore"), ".pi-subagents/\n").unwrap();
    fs::create_dir(repo.join(".pi-subagents")).unwrap();
    fs::write(repo.join(".pi-subagents/result.txt"), "ignored\n").unwrap();
    fs::write(repo.join("visible.txt"), "visible\n").unwrap();

    // Use a child process so the test never changes HOME for other tests.
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "workspace::tests::first_page_honors_global_gitignore"])
        .env(TEST_REPO, repo)
        .env("HOME", dir.path())
        .env("XDG_CONFIG_HOME", config)
        .env("GIT_CONFIG_GLOBAL", dir.path().join(".gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

#[test]
fn amend_waits_until_staged_files_are_visible() {
    let dir = tempdir().unwrap();
    let path = repository(&dir.path().join("repo"));
    commit_file(&path, "one\n", "first");
    fs::write(path.join("file.txt"), "two\n").unwrap();
    git(&path, &["add", "file.txt"]);
    let (app, mut window) = open_workspace(dir.path(), vec![path.clone()]);
    app.run_until_parked();

    update(&mut window, |this, window, cx| {
        let tab = this.tab_mut().unwrap();
        assert!(tab.tree.catalog.allows_commit(CommitMode::Amend, "updated"));
        let initial = Catalog::load_initial(&tab.tree.repo, Default::default()).unwrap();
        assert!(!initial.allows_commit(CommitMode::Amend, "updated"));
        assert!(!initial.allows_commit(CommitMode::AmendNoVerify, "updated"));
        tab.replace_tree(Worktree::from_catalog(tab.tree.repo.clone(), initial));
        tab.message.update(cx, |input, cx| input.set_value("updated", window, cx));
        this.commit(CommitMode::Amend, window, cx);
        assert!(!this.busy);
    });
    app.run_until_parked();
    assert_eq!(git(&path, &["show", "HEAD:file.txt"]), "one\n");
}

#[test]
fn local_tab_loads_its_page_before_the_rest_of_history() {
    let dir = tempdir().unwrap();
    let path = repository(&dir.path().join("repo"));
    commit_file(&path, "one\n", "first");
    commit_file(&path, "two\n", "second");
    git(&path, &["tag", "v1"]);
    git(&path, &["remote", "add", "origin", "../remote"]);
    let repo = Repository::open(&path).unwrap();

    let initial = Catalog::load_initial(&repo, Default::default()).unwrap();
    let clean = Worktree::from_catalog(repo.clone(), initial);
    assert!(clean.page == Page::Commit(0));
    assert!(!clean.catalog.history_loaded);
    assert!(clean.catalog.locations.is_empty());
    assert!(clean.catalog.sync.remotes().is_empty());
    assert!(clean.catalog.author.is_none());
    assert_eq!(clean.catalog.commits.len(), 1);
    assert_eq!(clean.catalog.commits[0].subject, "second");
    assert_eq!(clean.commit_files[0].path, Path::new("file.txt"));
    assert!(clean.commit_files[0].stats.is_none());

    fs::write(path.join("file.txt"), "working copy\n").unwrap();
    fs::write(path.join("new.txt"), "untracked\n").unwrap();
    let initial = Catalog::load_initial(&repo, Default::default()).unwrap();
    let provisional = Worktree::from_catalog(repo, initial);
    assert!(provisional.page == Page::Commit(0));
    assert!(provisional.catalog.status_pending);
    assert!(provisional.catalog.status.changes.is_empty());
    assert!(!provisional.catalog.history_loaded);
    assert_eq!(provisional.catalog.commits[0].subject, "second");

    let (app, window) = open_workspace(dir.path(), vec![path]);
    app.run_until_parked();
    inspect(&window, |this, _| {
        let tree = this.tree().unwrap();
        assert!(tree.page == Page::Working);
        assert!(tree.catalog.history_loaded);
        assert_eq!(tree.catalog.commits.len(), 2);
        assert!(!tree.catalog.status_pending);
        assert!(!tree.catalog.locations.is_empty());
        assert_eq!(tree.catalog.sync.remotes(), ["origin"]);
        assert!(tree.catalog.author.is_some());
        assert_eq!(tree.catalog.status.changes.len(), 2);
        assert_eq!(tree.catalog.status.changes[0].area, Area::Working);
        assert_eq!(tree.catalog.status.changes[0].file.stats.unwrap().additions, 1);
        assert_eq!(tree.catalog.status.changes[1].file.path, Path::new("new.txt"));
    });
}

#[test]
fn first_activation_reconciles_a_cached_page_but_preserves_the_users_choice() {
    for selected in [false, true] {
        let dir = tempdir().unwrap();
        let [target, active] = ["target", "active"].map(|name| repository(&dir.path().join(name)));
        commit_file(&target, "original\n", "initial");
        let (app, mut window) = open_workspace(dir.path(), vec![target.clone(), active]);
        app.run_until_parked();

        fs::write(target.join("file.txt"), "edited while inactive\n").unwrap();
        update(&mut window, |this, window, cx| {
            this.switch_tab(0, window, cx);
            assert!(this.tree().unwrap().page == Page::Commit(0));
            if selected {
                this.navigate(Page::Commit(0), window, cx);
            }
        });
        app.run_until_parked();
        inspect(&window, |this, _| {
            let tree = this.tree().unwrap();
            assert!(tree.catalog.status.has_changes());
            assert!((tree.page == Page::Working) == !selected);
        });
    }
}

#[test]
fn a_cached_tab_reports_an_unavailable_repository_and_recovers() {
    let dir = tempdir().unwrap();
    let [target, active] = ["target", "active"].map(|name| repository(&dir.path().join(name)));
    commit_file(&target, "original\n", "initial");
    let (app, mut window) = open_workspace(dir.path(), vec![target.clone(), active]);
    app.run_until_parked();

    let moved = dir.path().join("moved");
    fs::rename(&target, &moved).unwrap();
    update(&mut window, |this, window, cx| this.switch_tab(0, window, cx));
    app.run_until_parked();
    inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        assert!(tab.tree.catalog.history_loaded);
        assert!(tab.refresh_error.as_ref().unwrap().contains("showing the last known state"));
    });

    fs::rename(moved, &target).unwrap();
    update(&mut window, |this, window, cx| {
        this.switch_tab(1, window, cx);
        this.switch_tab(0, window, cx);
    });
    app.run_until_parked();
    inspect(&window, |this, _| assert!(this.tab().unwrap().refresh_error.is_none()));
}

#[test]
fn activation_reloads_history_after_unshallow_without_ref_changes() {
    let dir = tempdir().unwrap();
    let [source, active] = ["source", "active"].map(|name| repository(&dir.path().join(name)));
    commit_file(&source, "one\n", "first");
    commit_file(&source, "two\n", "second");
    let url = url::Url::from_file_path(&source).unwrap();
    git(dir.path(), &["clone", "--depth=1", url.as_str(), "shallow"]);
    let shallow = dir.path().join("shallow");
    let (app, mut window) = open_workspace(dir.path(), vec![shallow.clone(), active]);
    app.run_until_parked();

    update(&mut window, |this, window, cx| this.switch_tab(0, window, cx));
    app.run_until_parked();
    let before = inspect(&window, |this, _| this.tree().unwrap().catalog.clone());
    assert_eq!(before.commits.len(), 1);
    update(&mut window, |this, window, cx| this.switch_tab(1, window, cx));
    git(&shallow, &["fetch", "--unshallow"]);
    update(&mut window, |this, window, cx| this.switch_tab(0, window, cx));
    app.run_until_parked();
    inspect(&window, |this, _| {
        let after = &this.tree().unwrap().catalog;
        assert_eq!(after.head, before.head);
        assert!(after.locations == before.locations);
        assert_eq!(after.commits.len(), 2);
    });
}

#[test]
fn switching_back_reuses_history_and_catches_inactive_changes() {
    let dir = tempdir().unwrap();
    let [first, second] = ["first", "second"].map(|name| repository(&dir.path().join(name)));
    commit_file(&first, "initial\n", "initial");
    let (app, mut window) = open_workspace(dir.path(), vec![second, first.clone()]);
    app.run_until_parked();
    let history = inspect(&window, |this, _| this.tree().unwrap().catalog.commits.clone());

    update(&mut window, |this, window, cx| this.switch_tab(0, window, cx));
    fs::write(first.join("file.txt"), "edited while inactive\n").unwrap();
    update(&mut window, |this, window, cx| this.switch_tab(1, window, cx));
    app.run_until_parked();
    inspect(&window, |this, _| {
        let catalog = &this.tree().unwrap().catalog;
        assert!(catalog.status.has_changes());
        assert!(Arc::ptr_eq(&history, &catalog.commits));
    });

    update(&mut window, |this, window, cx| this.switch_tab(0, window, cx));
    commit_file(&first, "committed while inactive\n", "new commit");
    update(&mut window, |this, window, cx| this.switch_tab(1, window, cx));
    app.run_until_parked();
    inspect(&window, |this, _| {
        let catalog = &this.tree().unwrap().catalog;
        assert!(!catalog.status.has_changes());
        assert_eq!(catalog.commits[0].subject, "new commit");
    });
}

#[test]
fn restore_falls_back_when_the_saved_active_tab_is_missing() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    let missing = dir.path().join("missing");
    let session = dir.path().join("session.json");
    let projects = vec![repo.clone(), missing.clone()];
    Session { projects: projects.clone(), active: Some(missing) }.save(&session).unwrap();
    let (app, window) = open_workspace(dir.path(), Vec::new());
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert_eq!(this.tree().unwrap().repo.root(), repo);
        assert!(this.error.as_ref().unwrap().contains("missing"));
    });
    assert_eq!(Session::load(&session).unwrap(), Session { projects, active: Some(repo) });
}

fn tab_bounds(window: &TestAppWindow<Root>, index: usize) -> Bounds<Pixels> {
    inspect(window, |this, _| this.tab_scroll.bounds_for_item(index).unwrap())
}

fn tab_point(bounds: Bounds<Pixels>) -> Point<Pixels> {
    point(bounds.left() + px(10.), bounds.center().y)
}

fn drag_tab(
    window: &mut TestAppWindow<Root>,
    from: Bounds<Pixels>,
    to: Point<Pixels>,
    insertion_x: Option<Pixels>,
) {
    let start = tab_point(from);
    let move_event = |position| MouseMoveEvent {
        position,
        pressed_button: Some(MouseButton::Left),
        modifiers: Default::default(),
    };
    window.simulate_mouse_down(start, MouseButton::Left);
    let renders = inspect(window, |this, _| this.render_count);
    window.simulate_event(move_event(start + point(px(12.), px(0.))));
    window.simulate_event(move_event(to));
    window.update(|_, window, _| {
        let expected = insertion_x.map(|x| {
            Bounds::new(point(x, from.top()), size(px(2.), from.size.height))
                .scale(window.scale_factor())
        });
        let lines: Vec<_> = window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background.as_solid() == Some(rgb(0x0066cc).into()))
            .map(|quad| quad.bounds.intersect(&quad.content_mask.bounds))
            .collect();
        assert_eq!(lines, expected.as_slice());
    });
    for dx in [1., 2., 3.] {
        window.simulate_event(move_event(to + point(px(dx), px(0.))));
    }
    assert_eq!(inspect(window, |this, _| this.render_count), renders);
    window.simulate_mouse_up(to, MouseButton::Left);
    assert_eq!(
        inspect(window, |this, _| this.render_count),
        renders,
        "release {to:?} {insertion_x:?}"
    );
    let active = tab_bounds(window, inspect(window, |this, _| this.active));
    window.update(|_, window, _| {
        let active = active.scale(window.scale_factor());
        let quads = window.painted_quads();
        assert!(!quads.iter().any(|quad| quad.background.as_solid() == Some(rgb(0x0066cc).into())));
        assert!(quads.iter().any(|quad| {
            quad.bounds == active && quad.background.as_solid() == Some(rgb(0xc4cad0).into())
        }));
    });
}

#[test]
fn dragging_repository_tabs_preserves_selection_and_saves_order() {
    let dir = tempdir().unwrap();
    let [first, second, third] =
        ["first", "second", "third"].map(|name| repository(&dir.path().join(name)));
    let (app, mut window) =
        open_workspace(dir.path(), vec![first.clone(), second.clone(), third.clone()]);
    inspect(&window, |this, _| {
        assert!(this.tabs[..2].iter().all(|tab| tab.loaded().is_none()));
    });
    update(&mut window, |this, window, cx| {
        this.tab()
            .unwrap()
            .message
            .update(cx, |message, cx| message.set_value("Draft", window, cx));
    });
    let session = dir.path().join("session.json");
    window.draw();

    let (from, to) = (tab_bounds(&window, 0), tab_bounds(&window, 2));
    drag_tab(&mut window, from, tab_point(from), None);
    drag_tab(&mut window, from, tab_point(from) + point(px(0.), px(40.)), None);
    assert_eq!(
        Session::load(&session).unwrap(),
        Session {
            projects: vec![first.clone(), second.clone(), third.clone()],
            active: Some(third.clone()),
        }
    );
    drag_tab(&mut window, from, tab_point(to), Some(to.right() - px(2.)));
    assert_eq!(
        Session::load(&session).unwrap(),
        Session {
            projects: vec![second.clone(), third.clone(), first.clone()],
            active: Some(third.clone())
        }
    );

    let (from, to) = (tab_bounds(&window, 1), tab_bounds(&window, 0));
    drag_tab(&mut window, from, tab_point(to), Some(to.left()));
    inspect(&window, |this, cx| {
        assert_eq!(this.active, 0);
        assert_eq!(this.tree().unwrap().repo.root(), third);
        assert_eq!(this.tab().unwrap().message.read(cx).value(), "Draft");
    });
    assert_eq!(
        Session::load(&session).unwrap(),
        Session {
            projects: vec![third.clone(), second.clone(), first],
            active: Some(third.clone())
        }
    );
    let second_tab = tab_point(tab_bounds(&window, 1));
    window.simulate_click(second_tab, MouseButton::Left);
    assert_eq!(Session::load(&session).unwrap().active, Some(second));
    update(&mut window, |this, window, cx| this.switch_tab(2, window, cx));
    app.run_until_parked();
    update(&mut window, |this, window, cx| this.switch_tab(0, window, cx));
    inspect(&window, |this, cx| assert_eq!(this.tab().unwrap().message.read(cx).value(), "Draft"));
    assert_eq!(Session::load(&session).unwrap().active, Some(third));
}

#[test]
fn consecutive_settings_requests_open_one_window() {
    let dir = tempdir().unwrap();
    let (app, mut window) = open_workspace(dir.path(), Vec::new());
    update(&mut window, |this, _, cx| {
        this.open_settings(cx);
        this.open_preferences(true, cx);
    });
    app.run_until_parked();
    assert_eq!(app.windows().len(), 2);
}

#[test]
fn ai_setup_prompts_even_without_staged_changes() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    fs::write(repo.join("file.txt"), "unstaged\n").unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);

    update(&mut window, |this, window, cx| this.generate_message(window, cx));
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Cancel");
    app.run_until_parked();
    assert_eq!(app.windows().len(), 1);

    update(&mut window, |this, window, cx| this.generate_message(window, cx));
    app.simulate_prompt_answer("Open Settings…");
    app.run_until_parked();
    assert_eq!(app.windows().len(), 2);
    inspect(&window, |this, _| assert!(this.preferences.is_some()));
}

#[test]
fn configured_ai_explains_why_unstaged_changes_are_not_sent() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    fs::write(repo.join("file.txt"), "unstaged\n").unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    update(&mut window, |this, window, cx| {
        this.settings.ai.api_url = "https://example.com/v1/chat/completions".into();
        this.settings.ai.model = "test-model".into();
        this.generate_message(window, cx);
    });
    assert!(!app.has_pending_prompt());
    inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        assert!(tab.ai_job.is_none());
        assert!(tab.ai_error.as_ref().unwrap().starts_with("Stage changes"));
    });
}

#[test]
fn opens_one_settings_window_and_persists_sidebar_visibility() {
    let dir = tempdir().unwrap();
    let (app, mut window) = open_workspace(dir.path(), Vec::new());
    dispatch(&mut window, OpenSettings);
    assert_eq!(app.windows().len(), 2);
    dispatch(&mut window, OpenSettings);
    assert_eq!(app.windows().len(), 2);

    update(&mut window, |this, _, cx| this.toggle_locations(cx));
    assert!(!Settings::load(&dir.path().join("settings.json")).unwrap().show_locations);
}
