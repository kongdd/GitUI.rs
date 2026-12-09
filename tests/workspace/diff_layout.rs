use std::{cell::Cell, path::Path, rc::Rc};

use gitui_rs::patch::{Patch, lines};
use gpui::{
    Context, IntoElement, KeyBinding, MouseButton, MouseMoveEvent, Pixels, Render, TestApp, Window,
    canvas, div, point, prelude::*, px,
};
use gpui_base::{TextSelection, TextSelectionLayer, input::Copy};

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
                    .child(super::view(&self.patch, 0, self.split, self.pending, controls))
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
    app.update(gpui_component::init);
    app
}

#[test]
fn gutter_width_follows_visible_line_numbers() {
    let rows: Vec<_> = lines("@@ -9999,2 +99,2 @@\n context\n context\n").collect();
    assert_eq!(super::gutter_width(&rows[..2], false), px(30.));
    assert_eq!(super::gutter_width(&rows, false), px(37.));
    assert_eq!(super::gutter_width(&rows, true), px(51.));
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
fn copies_selected_lines_without_gutter_numbers() {
    for split in [false, true] {
        let mut app = diff_app();
        app.update(|cx| cx.bind_keys([KeyBinding::new("ctrl-c", Copy, Some("DiffTest"))]));
        let mut window = app.open_window(|_, _| MeasuredDiff {
            patch: Patch::new(Path::new("file.txt"), "@@ -1,2 +1,3 @@\n   ab\n cd\n+new\n".into()),
            split,
            editable: false,
            pending: None,
            height: Rc::default(),
        });
        window.draw();
        let x = if split { 101. } else { 30. };
        let y = super::NOTE_HEIGHT + super::LINE_HEIGHT / 2.;
        let start = point(px(x + 1.), px(y));
        let end = point(px(x + 16.), px(y + super::LINE_HEIGHT));
        window.simulate_mouse_down(start, MouseButton::Left);
        window.simulate_event(MouseMoveEvent {
            position: end,
            pressed_button: Some(MouseButton::Left),
            modifiers: Default::default(),
        });
        window.simulate_mouse_up(end, MouseButton::Left);
        window.draw();
        window.update(|_, window, cx| {
            assert_eq!(TextSelection::selected_text(window, cx), "  ab\ncd", "split={split}");
        });
        window.simulate_keystroke("ctrl-c");
        let copied = app.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some("  ab\ncd"), "split={split}");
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
        let _ = super::view(&patch, 0, split, None, Some(&controls));
        assert_eq!(count.get(), 1);
    }
}
