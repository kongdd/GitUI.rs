#[cfg(target_os = "macos")]
#[path = "changes_latency.rs"]
mod latency;

use std::{fs, sync::Arc};

use gitui_rs::{
    git::{Area, HunkAction},
    patch::Preview,
};
use gpui::{
    App, ListOffset, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    TestAppWindow, point, px, rgb,
};
use gpui_component::Root;
use tempfile::tempdir;

use crate::workspace::{
    FilePreview, HunkTarget, Tab,
    tests::{commit_file, fills, git, inspect, open_workspace, repository, update},
};

use super::{FILE_ROW_HEIGHT, Page};

#[test]
fn committed_file_menu_moves_pushed_head_changes_to_staged_locally() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    let origin = tempdir().unwrap();
    git(origin.path(), &["init", "--bare"]);
    git(&repo, &["remote", "add", "origin", origin.path().to_str().unwrap()]);
    commit_file(&repo, "first\n", "First commit");
    commit_file(&repo, "second\n", "Older commit");
    commit_file(&repo, "third\n", "Latest commit");
    git(&repo, &["push", "--set-upstream", "origin", "main"]);
    let published = git(&repo, &["rev-parse", "HEAD"]);
    let (app, mut window) = open_workspace(dir.path(), vec![repo.clone()]);
    app.run_until_parked();

    let right_click_file = |window: &mut TestAppWindow<Root>| {
        window.draw();
        let click = inspect(window, |this, _| {
            let summary = &this.tab().unwrap().summary;
            let bounds = summary.state.bounds_for_item(summary.file_row(0)).unwrap();
            point(bounds.left() + px(48.), bounds.top() + px(FILE_ROW_HEIGHT / 2.))
        });
        window.simulate_click(click, MouseButton::Right);
        fills(window, rgb(0xfcfcfd).into()).len()
    };
    update(&mut window, |this, window, cx| this.navigate(Page::Commit(1), window, cx));
    assert_eq!(right_click_file(&mut window), 0);
    update(&mut window, |this, window, cx| this.navigate(Page::Commit(0), window, cx));
    assert_eq!(right_click_file(&mut window), 1);
    window.simulate_keystrokes("down enter");
    app.run_until_parked();
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Move to Staged");
    app.run_until_parked();

    inspect(&window, |this, _| {
        let tree = this.tree().unwrap();
        assert!(tree.page == Page::Working);
        assert_eq!(tree.catalog.status.changes[0].area, Area::Staged);
        assert_eq!(tree.catalog.status.changes[0].file.path.to_str(), Some("file.txt"));
    });
    assert_ne!(git(&repo, &["rev-parse", "HEAD"]), published);
    assert_eq!(git(&repo, &["rev-parse", "origin/main"]), published);
    assert_eq!(git(origin.path(), &["rev-parse", "refs/heads/main"]), published);
    assert_eq!(right_click_file(&mut window), 0);
}

#[test]
fn commit_details_support_caret_navigation_and_multiline_copy() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "file", "Title\n\nFirst\n\nLast\u{2060}.");
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();
    update(&mut window, |this, window, cx| this.navigate(super::Page::Commit(0), window, cx));
    app.run_until_parked();
    window.draw();
    let bounds =
        inspect(&window, |this, _| this.tab().unwrap().summary.state.bounds_for_item(0).unwrap());
    let start = point(bounds.left() + px(20.), bounds.bottom() - px(87.));
    let end = point(start.x + px(70.), bounds.bottom() - px(24.));
    window.simulate_mouse_down(start, MouseButton::Left);
    window.simulate_event(MouseMoveEvent {
        position: end,
        pressed_button: Some(MouseButton::Left),
        modifiers: Default::default(),
    });
    window.simulate_mouse_up(end, MouseButton::Left);
    window.draw();
    let copy = app.read(|cx| if cx.platform_info().is_mac() { "cmd-c" } else { "ctrl-c" });
    window.simulate_keystroke(copy);
    assert_eq!(
        app.read_from_clipboard().and_then(|item| item.text()).as_deref(),
        Some("Title\nFirst\n\nLast\u{2060}.")
    );

    window.simulate_click(start, MouseButton::Left);
    let mut step = |key| {
        window.simulate_keystroke(key);
        let [caret] = fills(&mut window, rgb(gpui_interactions::CARET_COLOR).into())[..] else {
            panic!("missing commit caret after {key}");
        };
        caret
    };
    let title = step("home");
    assert!(step("right").left() > title.left());
    assert_eq!(step("left"), title);
    assert!(step("end").left() > title.left());
    assert_eq!(step("home"), title);
    let first = step("down");
    let blank = step("down");
    let last = step("down");
    assert!(title.top() < first.top() && first.top() < blank.top() && blank.top() < last.top());
    assert_eq!(step("up"), blank);
    assert_eq!(step("up"), first);
    assert_eq!(step("up"), title);

    let selection_color = app.read(|cx| gpui_base::Theme::global(cx).tokens.colors.selection);
    let mut select_and_copy = |keys: &[&str], expected: &str| {
        for key in keys {
            window.simulate_keystroke(key);
            window.draw();
        }
        assert!(!fills(&mut window, selection_color).is_empty(), "no selection after {keys:?}");
        window.simulate_keystroke(copy);
        assert_eq!(
            app.read_from_clipboard().and_then(|item| item.text()).as_deref(),
            Some(expected)
        );
    };
    select_and_copy(&["shift-right", "shift-right"], "Ti");
    select_and_copy(&["shift-left"], "T");
    select_and_copy(&["shift-end"], "Title");
    select_and_copy(&["end", "shift-home"], "Title");
    select_and_copy(
        &["home", "shift-down", "shift-down", "shift-down", "shift-end"],
        "Title\nFirst\n\nLast\u{2060}.",
    );
    select_and_copy(&["shift-up"], "Title\nFirst\n");
    if app.read(|cx| cx.platform_info().is_mac()) {
        select_and_copy(&["left", "down", "right", "cmd-shift-up"], "Title\nF");
        select_and_copy(&["cmd-shift-down"], "irst\n\nLast\u{2060}.");
    }
    window.simulate_keystroke("left");
    assert!(fills(&mut window, selection_color).is_empty());
    assert!(inspect(&window, |this, _| this.tree().unwrap().detail_file.is_none()));

    window.simulate_click(start, MouseButton::Left);
    window.draw();
    window.simulate_keystroke("home");
    window.draw();
    window.simulate_keystroke("shift-down");
    let [highlight] = fills(&mut window, selection_color)[..] else {
        panic!("a selection ending at the next line's start should only highlight the title");
    };
    assert_eq!(highlight.top(), title.top());
    window.simulate_keystroke(copy);
    assert_eq!(app.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("Title\n"));

    window.simulate_keystroke("shift-down");
    window.draw();
    window.simulate_keystroke("shift-down");
    let highlights = fills(&mut window, selection_color);
    assert!(highlights.iter().any(|bounds| bounds.top() == blank.top()));
    assert!(!highlights.iter().any(|bounds| bounds.top() == last.top()));
    window.simulate_keystroke(copy);
    assert_eq!(
        app.read_from_clipboard().and_then(|item| item.text()).as_deref(),
        Some("Title\nFirst\n\n")
    );
}

#[test]
fn file_headers_match_across_pages_and_only_list_rows_collapse() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "base\n", "Base");
    commit_file(&repo, "committed\n", "Edit file");
    fs::write(repo.join("file.txt"), "working\n").unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    let layout = [super::Page::Working, super::Page::Commit(0)].map(|page| {
        update(&mut window, |this, window, cx| this.navigate(page, window, cx));
        app.run_until_parked();
        let layouts = [None, Some(0)].map(|detail| {
            update(&mut window, |this, window, cx| this.show_detail_file(detail, window, cx));
            let [row] = fills(&mut window, rgb(0xd8e9f5).into()).try_into().unwrap();
            let stats = fills(&mut window, rgb(0xedbebe).into())
                .into_iter()
                .find(|chip| row.contains(&chip.center()))
                .expect("file line counts");
            let actions = fills(&mut window, rgb(0xaabfd0).into());
            assert_eq!(
                actions.iter().any(|button| row.contains(&button.center())),
                page == super::Page::Working
            );
            let click = point(row.left() + px(15.), row.center().y);
            window.simulate_click(click, MouseButton::Left);
            assert!(inspect(&window, |this, _| this.tree().unwrap().previews.is_expanded(0)));
            window.simulate_mouse_move(point(px(0.), px(0.)));
            (row.size, stats.left() - row.left())
        });
        assert_eq!(layouts[0], layouts[1]);
        layouts[0]
    });
    assert_eq!(layout[0], layout[1]);
}

#[test]
fn file_click_modifiers_replace_or_add_a_visual_range() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "base\n", "Base");
    fs::write(repo.join("file.txt"), "updated\n").unwrap();
    for path in ["b.txt", "c.txt", "d.txt"] {
        fs::write(repo.join(path), "untracked\n").unwrap();
    }
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();
    let files = inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        let mut files: Vec<_> = (0..tab.tree.file_count()).collect();
        files.sort_by_key(|&index| tab.summary.file_row(index));
        files
    });
    assert_eq!(files.len(), 4);
    let plain = Modifiers::default();
    let shift = Modifiers { shift: true, ..plain };
    let additive = if app.read(|cx| cx.platform_info().is_mac()) {
        Modifiers { platform: true, ..shift }
    } else {
        Modifiers { control: true, ..shift }
    };
    let mut click = |file: usize, modifiers, expected: &[usize]| {
        window.draw();
        let position = inspect(&window, |this, _| {
            let summary = &this.tab().unwrap().summary;
            let bounds = summary.state.bounds_for_item(summary.file_row(files[file])).unwrap();
            point(bounds.left() + px(15.), bounds.top() + px(18.))
        });
        window.simulate_event(MouseDownEvent {
            position,
            modifiers,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        window.simulate_event(MouseUpEvent {
            position,
            modifiers,
            button: MouseButton::Left,
            click_count: 1,
        });
        app.run_until_parked();
        let expanded = inspect(&window, |this, _| {
            let previews = &this.tree().unwrap().previews;
            (0..files.len()).filter(|&i| previews.is_expanded(files[i])).collect::<Vec<_>>()
        });
        assert_eq!(expanded, expected);
    };
    click(0, plain, &[0]);
    click(2, plain, &[0, 2]);
    click(3, shift, &[2, 3]);
    click(0, additive, &[0, 1, 2, 3]);
    click(1, shift, &[1, 2]);
}

#[test]
fn commit_file_headers_and_diffs_reach_the_list_edge() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, &"new line\n".repeat(80), "Add file");
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();

    let headers = fills(&mut window, rgb(0xd8e9f5).into());
    let viewport = inspect(&window, |this, _| this.tab().unwrap().summary.state.viewport_bounds());
    assert_eq!(headers.len(), 1);
    assert_eq!(headers[0].size.height, px(36.));
    assert_eq!(headers[0].left(), viewport.left());
    assert_eq!(headers[0].right(), viewport.right());

    window.simulate_click(
        point(headers[0].left() + px(12.), headers[0].top() - px(16.)),
        MouseButton::Left,
    );
    window.draw();
    app.run_until_parked();
    for _ in 0..2 {
        let gutters = fills(&mut window, rgb(0xf1f3f4).into());
        assert_eq!(gutters.iter().map(|gutter| gutter.left()).min(), Some(viewport.left()));
        update(&mut window, |this, _, cx| this.toggle_diff_layout(cx));
    }
    update(&mut window, |this, _, cx| {
        let summary = &this.tab().unwrap().summary;
        summary.scroll_to(ListOffset { item_ix: summary.file_row(0), offset_in_item: px(80.) });
        cx.notify();
    });
    let headers = fills(&mut window, rgb(0xd8e9f5).into());
    let pinned_y = viewport.top() + px(35.);
    let pinned = headers.iter().find(|header| header.top() == pinned_y).expect("pinned header");
    assert_eq!(pinned.left(), viewport.left());
    assert_eq!(pinned.right(), viewport.right());
}

#[test]
fn files_navigation_aligns_the_file_with_the_sticky_header() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    for index in 0..60 {
        fs::write(repo.join(format!("{index:02}.txt")), "new file\n").unwrap();
    }
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();
    for width in [1280., 800.] {
        window.update(|_, window, cx| {
            window.resize(gpui::size(px(width), px(720.)));
            window.bounds_changed(cx);
        });
        window.draw();
        let header_height = inspect(&window, |this, _| {
            let summary = &this.tab().unwrap().summary;
            summary.state.bounds_for_item(0).unwrap().size.height
        });
        update(&mut window, |this, window, cx| this.reveal_change(20, window, cx));
        window.draw();
        app.run_until_parked();
        window.draw();
        inspect(&window, |this, _| {
            let summary = &this.tab().unwrap().summary;
            let file = summary.state.bounds_for_item(summary.file_row(20)).unwrap();
            assert_eq!(file.top(), summary.state.viewport_bounds().top() + header_height);
            summary.scroll_to(ListOffset::default());
        });
    }
}

#[test]
fn viewport_previews_skip_overdraw_until_scrolled_into_view() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    for index in 0..80 {
        fs::write(repo.join(format!("{index:02}.txt")), "new file\n").unwrap();
    }
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();
    window.draw();

    let below = inspect(&window, |this, _| {
        let summary = &this.tab().unwrap().summary;
        (0..summary.file_rows.len())
            .find(|&index| {
                summary.state.item_is_below_viewport(summary.file_row(index)) == Some(true)
            })
            .expect("a measured file just outside the viewport")
    });
    update(&mut window, |this, _, cx| {
        this.select_file(0, None, Modifiers::default(), cx);
        this.select_file(below, None, Modifiers::default(), cx);
    });
    window.draw();
    app.run_until_parked();

    update(&mut window, |this, _, cx| {
        let tab = this.tab().unwrap();
        assert!(matches!(tab.tree.previews.get(0), Some(Preview::Ready(Ok(_)))));
        assert!(matches!(tab.tree.previews.get(below), Some(Preview::Loading)));
        tab.summary
            .scroll_to(ListOffset { item_ix: tab.summary.file_row(below), offset_in_item: px(0.) });
        cx.notify();
    });
    window.draw();
    app.run_until_parked();
    update(&mut window, |this, _, cx| {
        assert!(matches!(this.tree().unwrap().previews.get(below), Some(Preview::Ready(Ok(_)))));
        this.select_file(below, None, Modifiers::default(), cx);
        assert!(this.tree().unwrap().previews.get(below).is_none());
        this.select_file(below, None, Modifiers::default(), cx);
        let tab = this.tab().unwrap();
        assert!(matches!(tab.tree.previews.get(below), Some(Preview::Ready(Ok(_)))));
        assert!(!tab.tree.previews.needs_load(below));
    });
}

fn first_hunk(tab: &Tab) -> Arc<HunkTarget> {
    let Some(Preview::Ready(Ok(FilePreview::Text(patch)))) = tab.tree.previews.get(0) else {
        panic!("no patch");
    };
    Arc::new(HunkTarget {
        tab: tab.message.entity_id(),
        change: tab.tree.catalog.status.changes[0].clone(),
        patch: patch.snapshot().unwrap().clone(),
        header: patch.text().lines().find(|line| line.starts_with("@@ ")).unwrap().into(),
    })
}

#[test]
fn staging_a_hunk_preserves_the_scroll_anchor_and_other_previews() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    let base: String = (1..=28).map(|n| format!("line {n}\n")).collect();
    commit_file(&repo, &base, "base");
    let edited = base.replace("line 4\n", "stage me\n").replace("line 22\n", "keep me\n");
    fs::write(repo.join("file.txt"), edited).unwrap();
    fs::write(repo.join("other.txt"), "other preview\n").unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();
    let graph = inspect(&window, |this, _| this.tree().unwrap().catalog.graph.clone());

    update(&mut window, |this, window, cx| {
        this.watch.take();
        this.show_detail_file(Some(0), window, cx);
        let tab = this.tab_mut().unwrap();
        for index in 0..2 {
            tab.tree.previews.expand(index);
            let patch = tab.tree.preview_job(index)();
            tab.finish_preview(index, patch, cx);
        }
        let target = first_hunk(tab);
        tab.summary
            .state
            .scroll_to(ListOffset { item_ix: tab.summary.file_rows[0], offset_in_item: px(18.) });
        this.edit_hunk(HunkAction::Stage, target, window, cx);
        assert!(this.pending_stage.as_ref().unwrap().hunk().is_some());
        assert!(this.toolbar_status().is_none());
    });
    app.run_until_parked();

    inspect(&window, |this, _| {
        let tab = this.tab().unwrap();
        let tree = &tab.tree;
        assert!(Arc::ptr_eq(&graph, &tree.catalog.graph));
        let index = |area| {
            tree.catalog.status.changes.iter().position(|change| change.area == area).unwrap()
        };
        let working = index(Area::Working);
        assert_eq!(
            tree.catalog.status.changes[index(Area::Staged)].file.path.to_str(),
            Some("file.txt")
        );
        assert_eq!(tree.detail_file, Some(working));
        assert_eq!(
            tab.summary.state.logical_scroll_top(),
            ListOffset { item_ix: tab.summary.file_rows[working], offset_in_item: px(18.) }
        );
        let ready = |index| match tree.previews.get(index) {
            Some(Preview::Ready(Ok(FilePreview::Text(patch)))) => patch.text(),
            _ => panic!("preview {index} was not ready"),
        };
        assert!(ready(working).contains("+keep me"));
        assert!(!ready(working).contains("+stage me"));
        assert!(ready(index(Area::Untracked)).contains("+other preview"));
    });
}

#[test]
fn image_preview_survives_staging_and_uses_the_index_version() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    let path = repo.join("pixel.PNG");
    image::RgbaImage::from_pixel(2, 1, image::Rgba([255, 0, 0, 255])).save(&path).unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();

    let assert_image = |tab: &Tab, cx: &App| {
        let Some(Preview::Ready(Ok(FilePreview::Image {
            before: None,
            after: Some(image),
            deleted: false,
            ..
        }))) = tab.tree.previews.get(0)
        else {
            panic!("image preview was not ready");
        };
        let image = image.read(cx);
        assert_eq!(image.size(0), gpui::size(2.into(), 1.into()));
        assert_eq!(&image.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
    };
    update(&mut window, |this, window, cx| {
        this.watch.take();
        let tab = this.tab_mut().unwrap();
        tab.tree.previews.expand(0);
        tab.finish_preview(0, tab.tree.preview_job(0)(), cx);
        assert_image(tab, cx);
        let changes = tab.tree.catalog.status.changes.clone();
        this.change_index(changes, window, cx);
    });
    app.run_until_parked();

    // Removing the working copy must not affect the staged preview.
    fs::remove_file(path).unwrap();
    update(&mut window, |this, _, cx| {
        let tab = this.tab_mut().unwrap();
        assert_eq!(tab.tree.catalog.status.changes[0].area, Area::Staged);
        assert_image(tab, cx);
        tab.finish_preview(0, tab.tree.preview_job(0)(), cx);
        assert_image(tab, cx);
    });
}

#[test]
fn image_preview_releases_textures_on_replacement_and_collapse() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    image::RgbaImage::new(2, 2).save(repo.join("image.png")).unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();

    let load = |window: &mut _| {
        update(window, |this, window, cx| {
            this.watch.take();
            this.show_detail_file(Some(0), window, cx);
            let tab = this.tab_mut().unwrap();
            tab.finish_preview(0, tab.tree.preview_job(0)(), cx);
        });
        inspect(window, |this, cx| {
            let Some(Preview::Ready(Ok(FilePreview::Image { after: Some(image), .. }))) =
                this.tree().unwrap().previews.get(0)
            else {
                panic!("image preview was not ready");
            };
            image.read(cx).clone()
        })
    };
    let first = load(&mut window);
    window.draw();
    window.update(|_, window, _| assert!(window.has_image_atlas_entry(&first)));

    let second = load(&mut window);
    window.draw();
    window.update(|_, window, _| {
        assert!(!window.has_image_atlas_entry(&first));
        assert!(window.has_image_atlas_entry(&second));
    });

    update(&mut window, |this, _, cx| this.select_file(0, None, Modifiers::default(), cx));
    window.update(|_, window, _| assert!(!window.has_image_atlas_entry(&second)));
}

#[test]
fn image_comparison_keeps_the_original_when_the_file_is_deleted() {
    let dir = tempdir().unwrap();
    let path = repository(&dir.path().join("repo"));
    let image = path.join("image.png");
    let save = |color| image::RgbaImage::from_pixel(2, 2, image::Rgba(color)).save(&image).unwrap();
    save([255, 0, 0, 255]);
    let repo = gitui_rs::git::Repository::open(&path).unwrap();
    repo.change_index_batch(&repo.status().unwrap().changes).unwrap();
    repo.commit("Add image").unwrap();
    save([0, 255, 0, 255]);

    let preview = || {
        let changes = repo.status().unwrap().changes;
        FilePreview::working(&repo, &changes[0]).unwrap()
    };
    let FilePreview::Image {
        before: Some(before),
        after: Some(after),
        deleted: false,
        patch: None,
    } = preview()
    else {
        panic!("modified image should have both versions");
    };
    assert_eq!(&before.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
    assert_eq!(&after.as_bytes(0).unwrap()[..4], &[0, 255, 0, 255]);

    fs::remove_file(image).unwrap();
    let FilePreview::Image { before: Some(before), after: None, deleted: true, .. } = preview()
    else {
        panic!("deleted image should only show its original version");
    };
    assert_eq!(&before.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
}

#[cfg(unix)]
#[test]
fn raster_preview_shows_mode_only_changes() {
    use std::{os::unix::fs::PermissionsExt as _, process::Command};

    let dir = tempdir().unwrap();
    let root = repository(&dir.path().join("repo"));
    let image = root.join("image.png");
    image::RgbaImage::new(2, 2).save(&image).unwrap();
    assert!(
        Command::new("git")
            .current_dir(&root)
            .args(["config", "core.filemode", "true"])
            .status()
            .unwrap()
            .success()
    );
    fs::set_permissions(&image, fs::Permissions::from_mode(0o644)).unwrap();
    let repo = gitui_rs::git::Repository::open(&root).unwrap();
    repo.change_index_batch(&repo.status().unwrap().changes).unwrap();
    fs::set_permissions(&image, fs::Permissions::from_mode(0o755)).unwrap();

    let status = repo.status().unwrap();
    let FilePreview::Image { before: Some(_), after: Some(_), patch: Some(patch), .. } =
        FilePreview::working(&repo, &status.changes[0]).unwrap()
    else {
        panic!("expected two images and the mode change");
    };
    let lines: Vec<_> = patch.lines().map(|line| line.text).collect();
    assert_eq!(lines, ["old mode 100644", "new mode 100755"]);
}

#[test]
fn svg_preview_keeps_the_text_diff_and_ignores_linked_images() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    let linked = dir.path().join("linked.png");
    image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 255, 0, 255])).save(&linked).unwrap();
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 2 1">
  <rect width="1" height="1" fill="red"/>
  <image x="1" width="1" height="1" xlink:href="{}"/>
</svg>
"#,
        linked.display()
    );
    fs::write(repo.join("image.svg"), svg).unwrap();
    let (app, window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();

    inspect(&window, |this, _| {
        let preview = this.tab().unwrap().tree.preview_job(0)().unwrap();
        let FilePreview::Image {
            before: None,
            after: Some(image),
            deleted: false,
            patch: Some(patch),
        } = preview
        else {
            panic!("expected rendered SVG and text diff");
        };
        assert_eq!(image.size(0), gpui::size(192.into(), 96.into()));
        let pixels = image.as_bytes(0).unwrap();
        assert_eq!(&pixels[..4], &[0, 0, 255, 255]);
        assert_eq!(&pixels[96 * 4..97 * 4], &[0, 0, 0, 0]);
        assert!(patch.text().contains("+  <rect"));
    });
}

#[test]
fn stage_all_moves_the_files_before_the_index_write_finishes() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    for name in ["first.txt", "second.txt"] {
        fs::write(repo.join(name), "new file\n").unwrap();
    }
    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    app.run_until_parked();
    let staged = |this: &crate::workspace::Workspace| {
        this.tree().unwrap().catalog.status.pending_stats().staged.files
    };
    update(&mut window, |this, window, cx| {
        let changes = this.tree().unwrap().catalog.status.changes.clone();
        this.change_index(changes, window, cx);
        assert_eq!(staged(this), 2);
        assert!(this.pending_stage.is_some());
        assert_eq!(this.toolbar_status(), Some("Saving…"));
    });
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert!(this.pending_stage.is_none());
        assert!(this.toolbar_status().is_none());
        assert_eq!(staged(this), 2);
    });

    update(&mut window, |this, window, cx| {
        let changes = this.tree().unwrap().catalog.status.changes.clone();
        this.change_index(changes, window, cx);
        assert!(this.pending_stage.is_none());
        assert_eq!(this.toolbar_status(), Some("Saving…"));
    });
    app.run_until_parked();
    inspect(&window, |this, _| {
        assert!(this.toolbar_status().is_none());
        assert_eq!(staged(this), 0);
    });
}

#[test]
fn a_failed_index_write_restores_the_original_hunk() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "base\n", "base");
    fs::write(repo.join("file.txt"), "not staged\n").unwrap();
    let (app, mut window) = open_workspace(dir.path(), vec![repo.clone()]);
    app.run_until_parked();
    fs::write(repo.join(".git/index.lock"), "").unwrap();

    update(&mut window, |this, window, cx| {
        this.watch.take();
        let tab = this.tab_mut().unwrap();
        tab.tree.previews.expand(0);
        let patch = tab.tree.preview_job(0)();
        tab.finish_preview(0, patch, cx);
        let target = first_hunk(tab);
        this.edit_hunk(HunkAction::Stage, target, window, cx);
        assert!(this.pending_stage.as_ref().unwrap().hunk().is_none());
        assert_eq!(this.tree().unwrap().catalog.status.changes[0].area, Area::Staged);
    });
    app.run_until_parked();

    inspect(&window, |this, _| {
        assert!(this.pending_stage.is_none());
        assert!(this.tab().unwrap().failures[0].output.contains("index.lock"));
        let tab = this.tab().unwrap();
        assert_eq!(tab.tree.catalog.status.changes[0].area, Area::Working);
        assert!(first_hunk(tab).patch.contains("+not staged"));
    });
}
