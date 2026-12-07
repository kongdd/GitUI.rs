use std::{cell::Cell, path::Path, rc::Rc};

use gitui_rs::patch::{Patch, lines};
use gpui::{Context, IntoElement, Pixels, Render, TestApp, Window, canvas, div, prelude::*, px};

struct MeasuredDiff {
    patch: Patch,
    split: bool,
    height: Rc<Cell<Pixels>>,
}

impl Render for MeasuredDiff {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let height = self.height.clone();
        div().child(
            div().relative().w(px(140.)).child(super::view(&self.patch, self.split)).child(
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
