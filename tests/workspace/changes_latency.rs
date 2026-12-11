use std::{
    fs,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{Bounds, MouseButton, Pixels, Point, TestApp, TestAppWindow, point, px, size};
use gpui_component::Root;
use tempfile::tempdir;

use crate::workspace::tests::{inspect, open_workspace_with_app, repository, update};

type ChangesWindow = TestAppWindow<Root>;
const SAMPLES: usize = 30;
const WARM_BUDGET_MS: f64 = 16.7;
const UNCACHED_BUDGET_MS: f64 = 100.;

#[test]
#[ignore = "local release-build latency budget; run alone on an idle Mac"]
fn changes_latency_budget() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    let diff: String = (0..80).map(|n| format!("const VALUE_{n}: usize = {n};\n")).collect();
    fs::write(repo.join("00.rs"), diff).unwrap();
    for index in 1..100 {
        fs::write(repo.join(format!("{index:02}.txt")), "fixture\n").unwrap();
    }
    let app = TestApp::with_text_system_and_assets(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(gpui_kit_assets::Assets),
    );
    let (app, mut window) = open_workspace_with_app(app, dir.path(), vec![repo]);
    app.run_until_parked();
    window.simulate_resize(size(px(1200.), px(720.)));
    update(&mut window, |this, _, _| drop(this.watch.take()));
    window.draw();

    let header = first_row(&window);
    let click = point(header.left() + px(120.), header.center().y);
    click_to_frame(&mut window, click, Some(&app)); // Warm up the renderer and syntax engine.
    click_to_frame(&mut window, click, None);

    let mut uncached = Vec::new();
    let mut cached = Vec::new();
    let mut collapse = Vec::new();
    for _ in 0..SAMPLES {
        update(&mut window, |this, _, _| this.tab_mut().unwrap().tree.previews.reset());
        uncached.push(click_to_frame(&mut window, click, Some(&app)));
        assert!(first_row(&window).size.height > header.size.height);
        collapse.push(click_to_frame(&mut window, click, None));
        assert_eq!(first_row(&window).size.height, header.size.height);
        cached.push(click_to_frame(&mut window, click, None));
        assert!(first_row(&window).size.height > header.size.height);
        click_to_frame(&mut window, click, None);
    }

    assert_budget("collapse", &mut collapse, WARM_BUDGET_MS);
    assert_budget("cached expand", &mut cached, WARM_BUDGET_MS);
    assert_budget("uncached expand", &mut uncached, UNCACHED_BUDGET_MS);
}

fn first_row(window: &ChangesWindow) -> Bounds<Pixels> {
    inspect(window, |this, _| {
        let summary = &this.tab().unwrap().summary;
        summary.state.bounds_for_item(summary.file_row(0)).unwrap()
    })
}

fn click_to_frame(
    window: &mut ChangesWindow,
    click: Point<Pixels>,
    wait_for_preview: Option<&TestApp>,
) -> Duration {
    window.simulate_mouse_down(click, MouseButton::Left);
    let start = Instant::now();
    window.simulate_mouse_up(click, MouseButton::Left);
    window.draw();
    if let Some(app) = wait_for_preview {
        app.run_until_parked();
        window.draw();
    }
    start.elapsed()
}

fn assert_budget(name: &str, samples: &mut [Duration], budget_ms: f64) {
    samples.sort_unstable();
    let p95 = samples[(samples.len() * 95).div_ceil(100) - 1].as_secs_f64() * 1000.;
    println!("{name}: p95 {p95:.2} ms (budget {budget_ms} ms)");
    assert!(p95 <= budget_ms, "{name}: p95 {p95:.2} ms exceeds {budget_ms} ms");
}
