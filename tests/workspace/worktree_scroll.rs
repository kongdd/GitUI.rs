use std::{sync::Arc, time::Instant};

use gpui::{Bounds, MouseButton, Pixels, Point, TestApp, TestAppWindow, point, px, rgb, size};
use gpui_component::Root;
use tempfile::tempdir;

use super::{commit_file, fills, inspect, open_workspace_with_app, repository, update};

const WORKTREES: usize = 256;
const STEPS: usize = 120;

// cargo test --locked --release --bin gitui worktree_scroll_baseline -- --ignored --nocapture --test-threads=1
#[test]
#[ignore = "local release benchmark; run alone on an idle Mac"]
fn worktree_scroll_baseline() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    commit_file(&repo, "base\n", "base");
    let app = TestApp::with_text_system_and_assets(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(gpui_kit_assets::Assets),
    );
    let (app, mut window) = open_workspace_with_app(app, dir.path(), vec![repo]);
    app.run_until_parked();
    window.simulate_resize(size(px(1200.), px(720.)));
    update(&mut window, |this, _, cx| {
        drop(this.watch.take());
        let tab = this.tab_mut().unwrap();
        let catalog = Arc::make_mut(&mut tab.tree.catalog);
        catalog.locations = Arc::default();
        let list = Arc::make_mut(catalog.worktrees.as_mut().unwrap());
        let main = list.entries[0].clone();
        list.entries.extend((1..WORKTREES).map(|index| {
            let mut entry = main.clone();
            let name = format!("worktree-{index:03}");
            entry.path = main.path.with_file_name(&name);
            entry.branch = Some(name);
            entry.main = false;
            entry
        }));
        assert_eq!(list.entries.len(), WORKTREES);
        assert!(!tab.open_groups.contains("Worktrees"));
        cx.notify();
    });

    let panel = fills(&mut window, rgb(0xe1e2e3).into())
        .into_iter()
        .max_by_key(|bounds| bounds.size.height)
        .unwrap();
    let disclosure = point(panel.left() + px(18.), panel.top() + px(37.5));
    let cursor = panel.center();
    window.simulate_mouse_move(cursor);
    assert!(hovered_row(&mut window, cursor).is_none());
    window.simulate_click(disclosure, MouseButton::Left);
    window.simulate_mouse_move(cursor);
    assert!(inspect(&window, |this, _| this.tab().unwrap().open_groups.contains("Worktrees")));
    let row = hovered_row(&mut window, cursor).unwrap();

    // Keep the pointer over the same row and read its displacement from the painted quad.
    let cursor = row.center();
    window.simulate_mouse_move(cursor);
    window.simulate_scroll(cursor, point(px(0.), px(-7.)));
    let scrolled = hovered_row(&mut window, cursor).unwrap();
    assert_eq!(scrolled.top(), row.top() - px(7.));

    // Warm up both scroll directions along the same path before timing them.
    let mut samples = Vec::with_capacity(2 * STEPS);
    for measure in [false, true] {
        for delta in [-32., 32.] {
            for _ in 0..STEPS {
                let start = Instant::now();
                window.simulate_scroll(cursor, point(px(0.), px(delta)));
                window.draw();
                if measure {
                    samples.push(start.elapsed());
                }
            }
            let rendered = hovered_row(&mut window, cursor).unwrap();
            assert_eq!(rendered == scrolled, delta > 0.);
        }
    }
    samples.sort_unstable();
    for p in [50, 95] {
        let ms = samples[(samples.len() * p).div_ceil(100) - 1].as_secs_f64() * 1000.;
        println!(
            "{WORKTREES} worktrees, {} hot frames: p{p} {ms:.2} ms (GPUI CPU only)",
            samples.len()
        );
    }
    // TestApp builds the GPUI scene but does not submit it to a GPU or present it at vsync.
}

fn hovered_row(window: &mut TestAppWindow<Root>, cursor: Point<Pixels>) -> Option<Bounds<Pixels>> {
    fills(window, rgb(0xcdd2d5).into()).into_iter().find(|bounds| bounds.contains(&cursor))
}
