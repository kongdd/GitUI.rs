use std::fs;

use gpui::{Modifiers, MouseButton, TestAppWindow, point, px, rgb};
use gpui_component::Root;
use tempfile::tempdir;

use super::{Page, commit_file, dispatch, fills, git, inspect, open_workspace, repository, update};
use crate::Refresh;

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
