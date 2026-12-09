use std::{cell::Cell, path::Path, rc::Rc};

use gitui_rs::patch::{Patch, lines};
use gpui::{
    Context, IntoElement, KeyBinding, MouseButton, MouseMoveEvent, Pixels, Point, Render, TestApp,
    TestAppWindow, Window, canvas, div, point, prelude::*, px,
};
use gpui_base::{TextSelectionLayer, Theme, input::Copy};

struct MeasuredDiff {
    patch: Patch,
    split: bool,
    editable: bool,
    pending: Option<&'static str>,
    height: Rc<Cell<Pixels>>,
}

impl Render for MeasuredDiff {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let height = self.height.clone();
        let controls = |index, _: &str| div().id(("hunk-test", index)).w(px(70.)).h(px(19.));
        let controls = self.editable.then_some(&controls as _);
        div()
            .id("diff-test")
            .size_full()
            .focusable()
            .key_context("DiffTest")
            .on_action(super::copy_selection)
            .child(TextSelectionLayer)
            .child(
                div()
                    .relative()
                    .w(px(140.))
                    .child(super::view(
                        &self.patch,
                        0,
                        self.split,
                        self.pending,
                        controls,
                        &Default::default(),
                    ))
                    .child(
                        canvas(move |bounds, _, _| height.set(bounds.size.height), |_, _, _, _| {})
                            .absolute()
                            .inset_0(),
                    ),
            )
    }
}

fn diff_app() -> TestApp {
    let mut app = TestApp::new();
    app.update(|cx| {
        gpui_component::init(cx);
        cx.bind_keys([KeyBinding::new("ctrl-c", Copy, Some("DiffTest"))]);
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
    for split in [false, true] {
        let count = Cell::new(0);
        let controls = |index, _: &str| {
            assert_eq!(index, 0);
            count.set(count.get() + 1);
            div().id("test-controls")
        };
        let _ = super::view(&patch, 0, split, None, Some(&controls), &Default::default());
        assert_eq!(count.get(), 1);
    }
}
