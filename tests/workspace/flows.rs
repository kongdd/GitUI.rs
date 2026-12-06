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
use gpui::{
    Action, App, AppContext, Bounds, Context, Entity, MouseButton, MouseMoveEvent, Pixels, Point,
    TestApp, TestAppWindow, Window, point, px, rgb, size,
};
use gpui_component::Root;
use tempfile::tempdir;

use super::{
    Page, Update, Workspace, WorkspaceWindow,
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
        let view = cx.new(|_| WorkspaceWindow(view));
        Root::new(view, window, cx)
    });
    (app, window)
}

fn view(root: &Root, cx: &App) -> Entity<Workspace> {
    root.view().clone().downcast::<WorkspaceWindow>().unwrap().read(cx).0.clone()
}

fn inspect<R>(window: &TestAppWindow<Root>, f: impl FnOnce(&Workspace, &App) -> R) -> R {
    window.read(|root, cx| f(view(root, cx).read(cx), cx))
}

fn update(
    window: &mut TestAppWindow<Root>,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>),
) {
    window.update(|root, window, cx| view(root, cx).update(cx, |this, cx| f(this, window, cx)));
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
    });
    inspect(&window, |this, _| assert!(!this.tab().unwrap().split_diff));
    for split in [true, false] {
        update(&mut window, |this, _, cx| this.toggle_diff_layout(cx));
        window.draw();
        inspect(&window, |this, _| assert_eq!(this.tab().unwrap().split_diff, split));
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
fn highlights_the_file_row_and_only_the_button_under_the_pointer() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    for name in ["first.txt", "second.txt"] {
        fs::write(repo.join(name), "untracked\n").unwrap();
    }
    let (_app, mut window) = open_workspace(dir.path(), vec![repo]);
    let fills = |window: &mut TestAppWindow<Root>, color: gpui::Hsla| {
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
    };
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
    let (_app, mut window) =
        open_workspace(dir.path(), vec![first.clone(), second.clone(), third.clone()]);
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
    update(&mut window, |this, window, cx| {
        this.switch_tab(2, window, cx);
        this.switch_tab(0, window, cx);
    });
    assert_eq!(Session::load(&session).unwrap().active, Some(third));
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
