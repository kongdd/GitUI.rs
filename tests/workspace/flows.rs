use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

use gitui_rs::{
    chrome::ChangeSelection,
    git::{
        Area, CommitMode,
        history::{CommitAction, ResetMode},
    },
    patch::Preview,
    session::Session,
    settings::Settings,
};
use gpui::{Action, App, AppContext, Context, Entity, TestApp, TestAppWindow, Window};
use gpui_component::Root;
use tempfile::tempdir;

use super::{
    Page, Update, Workspace,
    history::{HistoryRequest, HistoryTarget},
};
use crate::{CloseRepository, NextFile, OpenSettings, PreviousFile, Refresh};

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git").current_dir(path).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

fn repository(path: &Path) -> PathBuf {
    fs::create_dir(path).unwrap();
    git(path, &["init", "-q", "-b", "main"]);
    git(path, &["config", "user.name", "Workspace Test"]);
    git(path, &["config", "user.email", "test@example.test"]);
    git(path, &["config", "commit.gpgsign", "false"]);
    git(path, &["config", "core.hooksPath", "/dev/null"]);
    path.canonicalize().unwrap()
}

fn commit_file(repo: &Path, content: &str, message: &str) {
    fs::write(repo.join("file.txt"), content).unwrap();
    git(repo, &["add", "file.txt"]);
    git(repo, &["commit", "-qm", message]);
}

fn open_workspace(config: &Path, paths: Vec<PathBuf>) -> (TestApp, TestAppWindow<Root>) {
    let mut app = TestApp::with_text_system_and_assets(
        Arc::new(gpui::NoopTextSystem::new()),
        Arc::new(gpui_kit_assets::Assets),
    );
    app.update(gpui_component::init);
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
        Root::new(view, window, cx)
    });
    (app, window)
}

fn view(root: &Root) -> Entity<Workspace> {
    root.view().clone().downcast().unwrap()
}

fn inspect<R>(window: &TestAppWindow<Root>, f: impl FnOnce(&Workspace, &App) -> R) -> R {
    window.read(|root, cx| f(view(root).read(cx), cx))
}

fn update(
    window: &mut TestAppWindow<Root>,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>),
) {
    window.update(|root, window, cx| view(root).update(cx, |this, cx| f(this, window, cx)));
}

fn dispatch(window: &mut TestAppWindow<Root>, action: impl Action) {
    window.draw();
    window.update(|_, window, cx| window.dispatch_action(Box::new(action), cx));
}

fn assert_patch(window: &mut TestAppWindow<Root>, app: &TestApp, added: &str) {
    window.draw();
    app.run_until_parked();
    inspect(window, |this, _| {
        let tree = this.tree().unwrap();
        assert_eq!(tree.detail_file, Some(0));
        let Some(Preview::Ready(Ok(patch))) = tree.previews.get(0) else {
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
        let Some(Preview::Ready(Ok(patch))) = this.tree().unwrap().previews.get(0) else {
            panic!("selected file has no patch");
        };
        assert!(!patch.tokens(2, true).is_empty());
        assert!(!patch.tokens(3, false).is_empty());
        assert_eq!(this.tab().unwrap().markdown_preview(0), None);
    });
    window.draw();
    update(&mut window, |this, _, cx| this.set_diff_layout(true, cx));
    window.draw();
}

#[test]
fn markdown_starts_in_source_and_switches_in_both_diff_layouts() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    let file = repo.join("README.md");
    fs::write(&file, "# 标题\n\n**旧版** `git`\n").unwrap();
    git(&repo, &["add", "README.md"]);
    git(&repo, &["commit", "-qm", "Add README"]);
    fs::write(&file, "# 标题\n\n**新版** `git`\n").unwrap();

    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    dispatch(&mut window, NextFile);
    assert_patch(&mut window, &app, "+**新版** `git`");
    inspect(&window, |this, _| {
        let Some(Preview::Ready(Ok(patch))) = this.tree().unwrap().previews.get(0) else {
            panic!("selected file has no patch");
        };
        let line = patch.markdown(4, false).unwrap();
        assert_eq!(line.text, "新版 git");
        assert_eq!(&line.text[line.changed.clone()], "新");
        assert_eq!(this.tab().unwrap().markdown_preview(0), Some(false));
    });
    for split in [false, true] {
        update(&mut window, |this, _, cx| this.set_diff_layout(split, cx));
        window.draw();
        for preview in [true, false] {
            update(&mut window, |this, _, cx| this.toggle_markdown_preview(0, cx));
            window.draw();
            inspect(&window, |this, _| {
                assert_eq!(this.tab().unwrap().markdown_preview(0), Some(preview));
            });
        }
    }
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
        this.update(Update::Index(changes), window, cx);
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
    update(&mut window, |this, window, cx| this.press_discard(unstaged, window, cx));
    assert_eq!(fs::read_to_string(&file).unwrap(), "unsaved changes\n");
    update(&mut window, |this, window, cx| this.press_discard(unstaged, window, cx));
    assert_eq!(fs::read_to_string(&file).unwrap(), "staged\n");
    assert_eq!(git(&repo, &["show", ":file.txt"]), "staged\n");
    inspect(&window, |this, _| {
        let changes = &this.tree().unwrap().catalog.status.changes;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].area, Area::Staged);
    });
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
