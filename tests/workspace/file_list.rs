use std::{fs, path::Path};

use gitui_rs::git::Area;
use gpui::{MouseButton, TestAppWindow, point, px};
use gpui_component::Root;
use tempfile::tempdir;

use crate::workspace::tests::{git, inspect, open_workspace, repository, update};

#[test]
fn files_tab_links_both_directions_without_replacing_the_summary() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    fs::create_dir(repo.join("src")).unwrap();
    fs::write(repo.join("src/main.rs"), "hello\n").unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();
    window.draw();
    let bounds =
        inspect(&window, |this, _| this.tab().unwrap().history_scroll.bounds_for_item(0).unwrap());
    let header = |x: f32| point(bounds.left() + bounds.size.width * x, bounds.top() - px(16.));
    window.simulate_click(header(0.75), MouseButton::Left);
    app.run_until_parked();
    window.draw();
    let click = inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        assert!(tab.files.visible);
        assert!(!tab.tree.previews.is_expanded(0));
        let item = tab.files.state.bounds_for_item(2).unwrap();
        point(item.left() + px(80.), item.center().y)
    });
    window.simulate_click(click, MouseButton::Left);
    app.run_until_parked();
    update(&mut window, |this, _, cx| {
        let tab = this.tab().unwrap();
        assert_eq!(tab.tree.detail_file, None);
        assert_eq!(tab.tree.file_selection.active(), Some(0));
        assert!(tab.tree.previews.is_expanded(0));
        this.toggle_folder(super::Folder::root(Area::Untracked), cx);
    });
    window.draw();
    for x in [0.25, 0.75] {
        window.simulate_click(header(x), MouseButton::Left);
        app.run_until_parked();
        window.draw();
    }
    update(&mut window, |this, _, cx| {
        assert_eq!(this.tab().unwrap().files.rows.len(), 1);
        this.select_file(0, None, Default::default(), cx);
        assert_eq!(this.tab().unwrap().files.rows.len(), 3);
    });
    window.simulate_click(header(0.25), MouseButton::Left);
    app.run_until_parked();
    inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        assert!(!tab.files.visible);
        assert!(!tab.tree.previews.is_expanded(0));
    });
}

#[test]
fn file_stats_and_status_open_the_diff_but_stage_does_not() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    for name in ["a.rs", "b.rs", "c.rs"] {
        fs::write(repo.join(name), "hello\n").unwrap();
    }
    let (app, mut window) = open_workspace(dir.path(), vec![repo.clone()]);
    app.run_until_parked();
    update(&mut window, |this, _, cx| {
        this.tab_mut().unwrap().files.visible = true;
        cx.notify();
    });
    for i in 0..3 {
        window.draw();
        let at = inspect(&window, |this, _| {
            let files = &this.tab().unwrap().files;
            let bounds = files.state.bounds_for_item(i + 1).unwrap();
            let offset = match i {
                0 => px(35.),                         // Line counts
                1 => px(12.),                         // Status
                _ => files.columns.width() + px(15.), // Stage
            };
            point(bounds.right() - offset, bounds.center().y)
        });
        window.simulate_mouse_move(at);
        window.draw();
        window.simulate_click(at, MouseButton::Left);
        app.run_until_parked();
        inspect(&window, |this, _| {
            let tree = this.tree().unwrap();
            let active = tree.file_selection.active().unwrap();
            assert_eq!(
                tree.file(active).0.path.to_str(),
                Some(if i == 0 { "a.rs" } else { "b.rs" })
            );
            assert!(tree.previews.is_expanded(active));
        });
    }
    assert_eq!(git(&repo, &["diff", "--cached", "--name-only"]).trim(), "c.rs");
}

#[test]
fn selection_reveals_offscreen_files_in_both_panes() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    for i in 0..80 {
        fs::write(repo.join(format!("{i:02}.jl")), "x = 1\n").unwrap();
    }
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();
    update(&mut window, |this, _, cx| {
        this.tab_mut().unwrap().files.visible = true;
        cx.notify();
    });
    window.draw();
    update(&mut window, |this, _, cx| this.select_file(79, None, Default::default(), cx));
    window.draw();
    inspect(&window, |this, _| {
        let list = &this.tab().unwrap().files;
        assert!(!list.state.item_is_below_viewport(80).unwrap());
        assert!(list.state.logical_scroll_top().item_ix > 0);
    });
    update(&mut window, |this, _, cx| this.reveal_change(60, cx));
    app.run_until_parked();
    window.draw();
    inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        assert_eq!(tab.tree.file_selection.active(), Some(60));
        assert!(tab.tree.previews.is_expanded(60));
        let top = tab.summary.scroll_anchor().item_ix;
        assert!(top > 30 && top <= tab.summary.file_row(60));
    });
}

#[test]
fn committed_files_are_read_only_and_follow_the_selected_commit() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    fs::create_dir(repo.join("src")).unwrap();
    fs::write(repo.join("src/main.rs"), "one\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "First"]);
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();
    update(&mut window, |this, _, cx| {
        this.tab_mut().unwrap().files.visible = true;
        cx.notify();
    });
    window.draw();
    let toggle = inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        let [super::Row::Folder(entry), super::Row::File(0, 1)] = tab.files.rows.as_slice() else {
            panic!("expected a commit tree");
        };
        assert!(entry.folder.area.is_none());
        let first = tab.files.state.bounds_for_item(0).unwrap();
        point(first.right() - px(15.), first.top() - px(14.))
    });
    window.simulate_click(toggle, MouseButton::Left);
    app.run_until_parked();
    window.draw();
    inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        assert!(matches!(tab.files.rows.as_slice(), [super::Row::File(0, 0)]));
        assert_eq!(tab.summary.file_row(0), 2);
    });
}

#[test]
fn folder_line_counts_include_collapsed_descendants_but_not_other_groups() {
    use super::{Folder, Layout, Row};
    use gitui_rs::git::{Change, ChangedFile, LineStats, Status};

    let change = |area, path: &str, stats| Change {
        area,
        file: ChangedFile { path: path.into(), old_path: None, code: 'M', stats },
    };
    let lines = |additions, deletions| Some(LineStats { additions, deletions });
    let status = Status {
        branch: "main".into(),
        changes: vec![
            change(Area::Working, "src/a.rs", lines(1, 3)),
            change(Area::Working, "src/sub/b.rs", lines(123, 4)),
            change(Area::Working, "src/data.bin", None),
            change(Area::Staged, "src/a.rs", lines(8, 9)),
        ],
    };
    let group = status.groups().find(|group| group.area == Area::Working).unwrap();
    let mut layout = Layout { enabled: true, ..Layout::default() };
    for collapsed in [false, true] {
        let mut rows = Vec::new();
        layout.append(&group, &status.changes, &mut rows);
        let Row::Folder(entry) = &rows[0] else { panic!("missing src") };
        assert_eq!(entry.lines, lines(124, 7));
        assert_eq!(entry.collapsed, collapsed);
        layout.collapsed.insert(Folder { area: Some(Area::Working), path: "src".into() });
    }
}

#[test]
fn folder_actions_respect_the_group_and_path_boundary() {
    use gitui_rs::git::{Change, ChangedFile};

    let change = |area, path: &str| Change {
        area,
        file: ChangedFile { path: path.into(), old_path: None, code: 'M', stats: None },
    };
    let changes = [
        change(Area::Working, "src/main.rs"),
        change(Area::Staged, "src/main.rs"),
        change(Area::Working, "src-old/main.rs"),
        change(Area::Untracked, "src/new.rs"),
    ];
    let folder = super::Folder { area: Some(Area::Working), path: "src".into() };
    assert!(folder.changes(&changes) == changes[..1]);
}

#[test]
fn folder_buttons_stage_and_unstage_only_descendants_even_when_collapsed() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    fs::create_dir_all(repo.join("src/git/sub")).unwrap();
    for name in ["src/git/mod.rs", "src/git/sub/file.rs", "src-other.rs"] {
        fs::write(repo.join(name), "new file\n").unwrap();
    }
    let (app, mut window) = open_workspace(dir.path(), vec![repo.clone()]);
    app.run_until_parked();
    update(&mut window, |this, _, cx| {
        this.tab_mut().unwrap().files.visible = true;
        cx.notify();
    });
    let click = |window: &mut TestAppWindow<Root>, area, action| {
        window.draw();
        let at = inspect(window, |this, _| {
            let summary = &this.tab().unwrap().files;
            let row = summary
                .rows
                .iter()
                .position(|row| {
                    matches!(row, super::Row::Folder(entry)
                    if entry.folder.area == Some(area) && entry.folder.path == Path::new("src/git"))
                })
                .unwrap();
            let bounds = summary.state.bounds_for_item(row).unwrap();
            let x = if action {
                bounds.right() - summary.columns.width() - px(15.)
            } else {
                bounds.left() + px(40.)
            };
            point(x, bounds.center().y)
        });
        window.simulate_mouse_move(at);
        window.draw();
        window.simulate_click(at, MouseButton::Left);
        app.run_until_parked();
    };
    click(&mut window, Area::Untracked, false);
    inspect(&window, |this, _| {
        let summary = &this.tab().unwrap().files;
        assert_eq!(
            summary.rows.iter().filter(|row| matches!(row, super::Row::File(..))).count(),
            1
        );
    });
    click(&mut window, Area::Untracked, true);
    assert_eq!(
        git(&repo, &["diff", "--cached", "--name-only"]).trim(),
        "src/git/mod.rs\nsrc/git/sub/file.rs"
    );
    click(&mut window, Area::Staged, true);
    assert!(git(&repo, &["diff", "--cached", "--name-only"]).is_empty());
    update(&mut window, |this, _, cx| {
        this.toggle_tree_view(cx);
    });
    window.draw();
    inspect(&window, |this, _| {
        let summary = &this.tab().unwrap().files;
        assert_eq!(
            summary.rows.iter().filter(|row| matches!(row, super::Row::File(..))).count(),
            3
        );
    });
}
