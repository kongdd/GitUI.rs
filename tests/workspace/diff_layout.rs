use std::{cell::Cell, path::Path, rc::Rc};

use gitui_rs::patch::{Patch, lines};
use gpui::{
    Bounds, Context, Focusable, IntoElement, KeyBinding, MouseButton, MouseMoveEvent, Pixels,
    Point, Render, ScaledPixels, ScrollHandle, TestApp, TestAppWindow, Window, WindowBounds,
    WindowOptions, canvas, div, point, prelude::*, px, rgb, size,
};
use gpui_base::{TextSelectionLayer, Theme, input::Copy};
use gpui_component::menu::{ContextMenuExt, PopupMenuItem};

struct MeasuredDiff {
    patch: Patch,
    split: bool,
    editable: bool,
    pending: Option<&'static str>,
    height: Rc<Cell<Pixels>>,
}

impl Render for MeasuredDiff {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scroll = window.use_state(cx, |_, _| ScrollHandle::new()).read(cx).clone();
        let navigation =
            super::navigation(&self.patch, self.split, Some(scroll.clone()), window, cx);
        let height = self.height.clone();
        let controls = |index, _: &str| div().id(("hunk-test", index)).w(px(70.)).h(px(19.));
        let controls = self.editable.then_some(&controls as _);
        div()
            .id("diff-test")
            .size_full()
            .focusable()
            .key_context("DiffTest")
            .on_action(gpui_interactions::copy_selection)
            .on_action(|_: &crate::PreviousFile, _, _| panic!("diff arrow reached file navigation"))
            .on_action(|_: &crate::NextFile, _, _| panic!("diff arrow reached file navigation"))
            .child(TextSelectionLayer)
            .child(
                div()
                    .id("diff-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(
                        div()
                            .relative()
                            .w(px(140.))
                            .child(
                                super::view(
                                    &self.patch,
                                    0,
                                    self.split,
                                    self.pending,
                                    controls,
                                    &Default::default(),
                                    &navigation,
                                )
                                .context_menu(
                                    move |menu, _, cx| {
                                        navigation.preserve_for_menu(&menu.focus_handle(cx));
                                        menu.item(PopupMenuItem::new("Copy Line Address"))
                                    },
                                ),
                            )
                            .child(
                                canvas(
                                    move |bounds, _, _| height.set(bounds.size.height),
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            ),
                    ),
            )
    }
}

fn diff_app() -> TestApp {
    let mut app = TestApp::new();
    app.update(|cx| {
        gpui_component::init(cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-c", Copy, Some("DiffTest")),
            KeyBinding::new("left", crate::PreviousFile, Some("DiffTest")),
            KeyBinding::new("right", crate::NextFile, Some("DiffTest")),
        ]);
    });
    app
}

fn drag_selection(
    window: &mut TestAppWindow<MeasuredDiff>,
    start: Point<Pixels>,
    end: Point<Pixels>,
) {
    window.simulate_mouse_down(start, MouseButton::Left);
    window.simulate_event(MouseMoveEvent {
        position: end,
        pressed_button: Some(MouseButton::Left),
        modifiers: Default::default(),
    });
    window.simulate_mouse_up(end, MouseButton::Left);
    window.draw();
}

fn carets(window: &mut TestAppWindow<MeasuredDiff>) -> Vec<Bounds<ScaledPixels>> {
    window.update(|_, window, _| {
        window
            .painted_quads()
            .iter()
            .filter(|quad| {
                quad.background.as_solid() == Some(rgb(gpui_interactions::CARET_COLOR).into())
            })
            .map(|quad| quad.bounds)
            .collect()
    })
}

fn click(window: &mut TestAppWindow<MeasuredDiff>, x: f32, y: f32) {
    let position = point(px(x), px(y));
    window.simulate_mouse_down(position, MouseButton::Left);
    window.simulate_mouse_up(position, MouseButton::Left);
    window.draw();
}

#[test]
fn clicking_diff_text_places_one_caret_without_interfering_with_selection() {
    for split in [false, true] {
        let mut app = diff_app();
        let mut window = app.open_window(|_, _| MeasuredDiff {
            patch: Patch::new(Path::new("file.txt"), "@@ -1 +1 @@\n-abcdef\n+uvwxyz\n".into()),
            split,
            editable: false,
            pending: None,
            height: Rc::default(),
        });
        window.draw();
        assert!(carets(&mut window).is_empty());

        let (x, y) = if split { (89., 21.) } else { (33., 36.) };
        click(&mut window, x, y);
        let [first] = carets(&mut window)[..] else { panic!("missing caret, split={split}") };
        let scale = window.update(|_, window, _| window.scale_factor());
        assert_eq!(first.size.width, px(1.5).scale(scale));
        click(&mut window, x + 20., y);
        let [second] = carets(&mut window)[..] else { panic!("missing caret, split={split}") };
        assert!(second.left() > first.left());
        assert_eq!(second.top(), first.top());

        let interval = app.read(|cx| Theme::global(cx).cursor_blink.interval().unwrap());
        app.run_until_parked();
        app.advance_clock(interval);
        window.draw();
        assert!(carets(&mut window).is_empty());
        app.advance_clock(interval);
        window.draw();
        assert_eq!(carets(&mut window), [second]);

        drag_selection(&mut window, point(px(x), px(y)), point(px(x + 24.), px(y)));
        assert!(carets(&mut window).is_empty());
        window.simulate_keystroke("ctrl-c");
        assert!(app.read_from_clipboard().and_then(|item| item.text()).is_some());

        click(&mut window, x, y);
        assert_eq!(carets(&mut window).len(), 1);
        click(&mut window, 3., y);
        assert!(carets(&mut window).is_empty());
    }
}

#[test]
fn opening_and_dismissing_the_diff_menu_keeps_the_caret_in_place() {
    let mut app = diff_app();
    let mut window = app.open_window(|_, _| MeasuredDiff {
        patch: Patch::new(Path::new("file.txt"), "@@ -1,2 +1,2 @@\n abc\n def\n".into()),
        split: false,
        editable: false,
        pending: None,
        height: Rc::default(),
    });
    window.draw();
    click(&mut window, 34., 21.);
    let initial = carets(&mut window);
    assert_eq!(initial.len(), 1);
    let patch_focus = window.update(|_, window, cx| window.focused(cx)).unwrap();

    let position = point(px(62.), px(36.));
    window.simulate_mouse_down(position, MouseButton::Right);
    window.simulate_mouse_up(position, MouseButton::Right);
    window.draw();
    let menu_focus = window.update(|_, window, cx| window.focused(cx)).unwrap();
    assert!(menu_focus != patch_focus);
    assert_eq!(carets(&mut window), initial);

    window.simulate_keystroke("escape");
    window.draw();
    assert!(window.update(|_, window, _| patch_focus.is_focused(window)));
    assert_eq!(carets(&mut window), initial);
}

#[test]
fn clicking_wrapped_diff_text_places_the_caret_on_the_clicked_visual_row() {
    let mut app = diff_app();
    let mut window = app.open_window(|_, _| MeasuredDiff {
        patch: Patch::new(Path::new("file.txt"), format!("@@ -0,0 +1 @@\n+{}\n", "字".repeat(30))),
        split: false,
        editable: false,
        pending: None,
        height: Rc::default(),
    });
    window.draw();
    click(&mut window, 31., 21.);
    let [first] = carets(&mut window)[..] else { panic!("missing first-row caret") };
    click(&mut window, 31., 36.);
    let [second] = carets(&mut window)[..] else { panic!("missing wrapped-row caret") };
    assert_eq!(first.left(), second.left());
    let scale = window.update(|_, window, _| window.scale_factor());
    assert_eq!(second.top() - first.top(), px(super::LINE_HEIGHT).scale(scale));
    assert_eq!(arrow(&mut window, "up"), first);
    let first_end = arrow(&mut window, "end");
    assert!(first_end.left() > first.left());
    assert_eq!(first_end.top(), first.top());
    assert_eq!(arrow(&mut window, "home"), first);

    assert_eq!(arrow(&mut window, "down"), second);
    let second_end = arrow(&mut window, "end");
    assert!(second_end.left() > second.left());
    assert_eq!(second_end.top(), second.top());
    assert_eq!(arrow(&mut window, "home"), second);

    assert_eq!(arrow(&mut window, "shift-up"), first);
    window.update(|_, window, cx| {
        let color = Theme::global(cx).tokens.colors.selection;
        let mut selected = window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background.as_solid() == Some(color));
        let row = selected.next().unwrap();
        assert_eq!(row.bounds.right(), first_end.left());
        assert!(selected.next().is_none());
    });
    window.simulate_keystroke("ctrl-c");
    let copied = app.read_from_clipboard().and_then(|item| item.text()).unwrap();
    assert!(!copied.is_empty() && copied.chars().count() < 30);
    assert!(copied.chars().all(|ch| ch == '字'));
}

fn arrow(window: &mut TestAppWindow<MeasuredDiff>, key: &str) -> Bounds<ScaledPixels> {
    window.simulate_keystroke(key);
    window.draw();
    let [caret] = carets(window)[..] else { panic!("missing caret after {key}") };
    caret
}

#[test]
fn arrow_keys_move_the_caret_and_remember_its_column_across_shorter_rows() {
    let mut app = diff_app();
    let mut window = app.open_window(|_, _| MeasuredDiff {
        patch: Patch::new(Path::new("file.txt"), "@@ -1,3 +1,3 @@\n abcdef\n x\n uvwxyz\n".into()),
        split: false,
        editable: false,
        pending: None,
        height: Rc::default(),
    });
    window.draw();
    click(&mut window, 51., 21.);
    let [initial] = carets(&mut window)[..] else { panic!("missing initial caret") };
    assert!(arrow(&mut window, "right").left() > initial.left());
    assert_eq!(arrow(&mut window, "left"), initial);
    let short = arrow(&mut window, "down");
    assert!(short.left() < initial.left() && short.top() > initial.top());
    let last = arrow(&mut window, "down");
    assert_eq!(last.left(), initial.left());
    assert!(last.top() > short.top());
    assert_eq!(arrow(&mut window, "up"), short);
    assert_eq!(arrow(&mut window, "up"), initial);

    assert_eq!(arrow(&mut window, "shift-down"), short);
    assert_eq!(arrow(&mut window, "shift-down"), last);
    assert_eq!(arrow(&mut window, "up"), initial);
    assert_eq!(arrow(&mut window, "down"), short);
    assert_eq!(arrow(&mut window, "down"), last);
    assert_eq!(arrow(&mut window, "shift-up"), short);
    assert_eq!(arrow(&mut window, "shift-up"), initial);
    assert_eq!(arrow(&mut window, "down"), last);
}

#[test]
fn arrow_keys_cross_line_ends_without_switching_split_panes() {
    let mut app = diff_app();
    let mut window = app.open_window(|_, _| MeasuredDiff {
        patch: Patch::new(Path::new("file.txt"), "@@ -1,3 +1,2 @@\n a\n-b\n c\n".into()),
        split: true,
        editable: false,
        pending: None,
        height: Rc::default(),
    });
    window.draw();
    click(&mut window, 108., 21.);
    let [initial] = carets(&mut window)[..] else { panic!("missing initial caret") };
    let start = arrow(&mut window, "home");
    assert!(start.left() < initial.left());
    assert_eq!(start.top(), initial.top());
    assert_eq!(arrow(&mut window, "end"), initial);
    let next = arrow(&mut window, "right");
    assert!(next.left() < initial.left() && next.top() > initial.top());
    assert_eq!(arrow(&mut window, "left"), initial);
    assert_eq!(arrow(&mut window, "down").top(), next.top());
    let last = arrow(&mut window, "right");
    assert_eq!(arrow(&mut window, "right"), last);
    assert_eq!(arrow(&mut window, "down"), last);

    assert_eq!(arrow(&mut window, "shift-up").top(), start.top());
    assert_eq!(arrow(&mut window, "shift-home"), start);
    window.simulate_keystroke("ctrl-c");
    assert_eq!(app.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("a\nc"));
    if app.read(|cx| cx.platform_info().is_mac()) {
        assert_eq!(arrow(&mut window, "right"), last);
        assert_eq!(arrow(&mut window, "cmd-shift-up"), start);
        window.simulate_keystroke("ctrl-c");
        assert_eq!(app.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("a\nc"));
    }
}

#[test]
fn moving_the_caret_below_the_viewport_scrolls_the_diff() {
    let mut app = diff_app();
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(180.), px(58.)));
    let options =
        WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
    let mut window = app.open_window_with_options(options, |_, _| MeasuredDiff {
        patch: Patch::new(Path::new("file.txt"), "@@ -1,4 +1,4 @@\n a\n b\n c\n d\n".into()),
        split: false,
        editable: false,
        pending: None,
        height: Rc::default(),
    });
    window.draw();
    click(&mut window, 31., 36.);
    arrow(&mut window, "down");
    arrow(&mut window, "down");
    window.draw();
    let [caret] = carets(&mut window)[..] else { panic!("missing caret after scroll") };
    let scale = window.update(|_, window, _| window.scale_factor());
    assert_eq!(caret.bottom(), px(58.).scale(scale));
}

#[test]
fn gutter_width_follows_visible_line_numbers() {
    assert_eq!(super::gutter_width(9), px(15.));
    assert_eq!(super::gutter_width(10), px(22.));
    assert_eq!(super::gutter_width(99), px(22.));
    assert_eq!(super::gutter_width(100), px(29.));
}

#[test]
fn unified_diff_shows_gutters_for_existing_file_sides() {
    let narrow = Some(px(15.));
    let wide = Some(px(29.));
    for (patch, expected) in [
        ("@@ -100 +5 @@\n-\n+added\n", [wide, narrow]),
        ("@@ -1,0 +1 @@\n+added\n", [narrow, narrow]),
        ("new file mode 100644\n@@ -0,0 +1 @@\n+added\n", [None, narrow]),
        ("deleted file mode 100644\n@@ -1 +0,0 @@\n-removed\n", [narrow, None]),
    ] {
        assert_eq!(super::unified_gutters(&lines(patch).collect::<Vec<_>>()), expected);
    }
}

#[test]
fn a_long_source_line_wraps_in_unified_diff_but_stays_aligned_in_split_diff() {
    let mut app = diff_app();
    let height = Rc::new(Cell::new(px(0.)));
    let mut window = app.open_window(|_, _| MeasuredDiff {
        patch: Patch::new(
            Path::new("README.md"),
            format!(
                "new file mode 100644\n@@ -0,0 +1 @@\n+[link](https://example.org/{})\n",
                "目录/".repeat(20),
            ),
        ),
        split: false,
        editable: false,
        pending: None,
        height: height.clone(),
    });
    window.draw();
    assert!(height.get() > px(56.), "unified diff height: {:?}", height.get());
    window.update(|diff, _, cx| {
        diff.split = true;
        cx.notify();
    });
    window.draw();
    assert_eq!(height.get(), px(43.));
}

#[test]
fn hunk_rows_are_taller_only_when_they_have_controls() {
    let mut app = diff_app();
    let height = Rc::new(Cell::new(px(0.)));
    let mut window = app.open_window(|_, _| MeasuredDiff {
        patch: Patch::new(
            Path::new("file.txt"),
            "@@ -1 +1 @@\n-a\n+b\n@@ -10 +10 @@\n-c\n+d\n\\ No newline at end of file\n".into(),
        ),
        split: false,
        editable: true,
        pending: None,
        height: height.clone(),
    });
    window.draw();
    assert_eq!(height.get(), px(116.));
    window.update(|diff, _, cx| {
        diff.split = true;
        cx.notify();
    });
    window.draw();
    assert_eq!(height.get(), px(86.));
    window.update(|diff, _, cx| {
        diff.editable = false;
        cx.notify();
    });
    window.draw();
    assert_eq!(height.get(), px(72.));

    window.update(|diff, _, cx| {
        diff.editable = true;
        diff.pending = Some("@@ -1 +1 @@");
        cx.notify();
    });
    window.draw();
    assert_eq!(height.get(), px(50.));
    window.update(|diff, _, cx| {
        diff.split = false;
        cx.notify();
    });
    window.draw();
    assert_eq!(height.get(), px(65.));
}

#[test]
fn highlights_and_copies_blank_diff_rows_without_gutter_numbers() {
    for split in [false, true] {
        let mut app = diff_app();
        let mut window = app.open_window(|_, _| MeasuredDiff {
            patch: Patch::new(
                Path::new("file.txt"),
                "@@ -10000,3 +1,4 @@\n   a\u{2063}\u{2060}b\n   \n+\n cd\n".into(),
            ),
            split,
            editable: false,
            pending: None,
            height: Rc::default(),
        });
        window.draw();
        let x = if split { 86. } else { 58. };
        let y = super::NOTE_HEIGHT + super::LINE_HEIGHT / 2.;
        let start = point(px(x + 1.), px(y));
        let end = point(px(x + 16.), px(y + 3. * super::LINE_HEIGHT));
        let blank = point(px(x + 2.), px(y + 2. * super::LINE_HEIGHT));
        let highlighted = |_: &mut MeasuredDiff, window: &mut Window, cx: &mut Context<_>| {
            let color = Theme::global(cx).tokens.colors.selection;
            let blank = blank.scale(window.scale_factor());
            window.painted_quads().iter().any(|quad| {
                quad.background.as_solid() == Some(color)
                    && quad.bounds.intersect(&quad.content_mask.bounds).contains(&blank)
            })
        };
        assert!(!window.update(highlighted), "split={split}");
        drag_selection(&mut window, start, end);
        assert!(window.update(highlighted), "split={split}");
        window.simulate_keystroke("ctrl-c");
        let copied = app.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some("  a\u{2063}\u{2060}b\n  \n\ncd"), "split={split}");

        click(&mut window, x + 1., y);
        let first_end = arrow(&mut window, "end");
        arrow(&mut window, "home");
        for _ in 0..3 {
            arrow(&mut window, "shift-down");
        }
        arrow(&mut window, "shift-end");
        assert!(window.update(highlighted), "split={split}");
        window.update(|_, window, cx| {
            let color = Theme::global(cx).tokens.colors.selection;
            let blank = blank.scale(window.scale_factor());
            let mut rows = window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background.as_solid() == Some(color));
            let first = rows.find(|quad| quad.bounds.top() == first_end.top()).unwrap();
            assert_eq!(first.bounds.right(), first_end.left());
            let empty = rows.find(|quad| quad.bounds.contains(&blank)).unwrap();
            assert!(empty.bounds.size.width < px(10.).scale(window.scale_factor()));
        });
        window.simulate_keystroke("ctrl-c");
        let copied = app.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some("  a\u{2063}\u{2060}b\n  \n\ncd"), "split={split}");
    }
}

#[test]
fn copies_partial_whitespace_rows_at_either_end_of_a_cross_line_selection() {
    let mut app = diff_app();
    let mut window = app.open_window(|_, _| MeasuredDiff {
        patch: Patch::new(
            Path::new("file.txt"),
            "@@ -1,3 +1,3 @@\n ab\n \u{a0}     \n cd\n".into(),
        ),
        split: false,
        editable: false,
        pending: None,
        height: Rc::default(),
    });
    window.draw();
    let y = super::NOTE_HEIGHT + super::LINE_HEIGHT / 2.;
    let at = |x: f32, row: f32| point(px(30. + x), px(y + row * super::LINE_HEIGHT));
    let selections = [(at(1., 0.), at(12., 1.), "ab\n\u{a0}"), (at(38., 1.), at(16., 2.), " \ncd")];
    for (start, end, expected) in selections {
        drag_selection(&mut window, start, end);
        window.simulate_keystroke("ctrl-c");
        let copied = app.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some(expected));
    }
}

#[test]
fn a_truncated_hunk_has_no_controls() {
    let patch = Patch::new(
        Path::new("file.txt"),
        format!("@@ -1 +1 @@\n-a\n+b\n@@ -10,0 +10,800 @@\n{}", "+line\n".repeat(800)),
    );
    let mut lines = patch.lines();
    let visible: Vec<_> = lines.by_ref().take(super::VISIBLE_LINES).collect();
    let cutoff = super::hunk_cutoff(&visible, lines.next().as_ref());
    assert_eq!(cutoff, 3);
}
