use std::{cell::Cell, path::Path, rc::Rc};

use gitui_rs::patch::{Patch, lines};
use gpui::{Context, IntoElement, Pixels, Render, TestApp, Window, canvas, div, prelude::*, px};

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
        let controls = |index, _: &str| div().id(("hunk-test", index)).w(px(70.)).h(px(21.));
        let controls = self.editable.then_some(&controls as _);
        div().child(
            div()
                .relative()
                .w(px(140.))
                .child(super::view(&self.patch, self.split, self.pending, controls))
                .child(
                    canvas(move |bounds, _, _| height.set(bounds.size.height), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                ),
        )
    }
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
    let mut app = TestApp::new();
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
    assert!(height.get() > px(58.), "unified diff height: {:?}", height.get());
    window.update(|diff, _, cx| {
        diff.split = true;
        cx.notify();
    });
    window.draw();
    assert_eq!(height.get(), px(45.));
}

#[test]
fn controls_enlarge_only_hunk_headers_in_both_layouts() {
    let mut app = TestApp::new();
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
    assert_eq!(height.get(), px(133.));
    window.update(|diff, _, cx| {
        diff.split = true;
        cx.notify();
    });
    window.draw();
    assert_eq!(height.get(), px(103.));

    window.update(|diff, _, cx| {
        diff.pending = Some("@@ -1 +1 @@");
        cx.notify();
    });
    window.draw();
    assert_eq!(height.get(), px(59.));
    window.update(|diff, _, cx| {
        diff.split = false;
        cx.notify();
    });
    window.draw();
    assert_eq!(height.get(), px(74.));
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
        let _ = super::view(&patch, split, None, Some(&controls));
        assert_eq!(count.get(), 1);
    }
}
