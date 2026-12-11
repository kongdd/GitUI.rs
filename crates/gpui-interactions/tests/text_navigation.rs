use std::rc::Rc;

use gpui::{
    Bounds, Context, MouseButton, Render, ScaledPixels, TestApp, TestAppWindow, Window, div, point,
    prelude::*, px, rgb,
};
use gpui_base::{TextSelectionLayer, Theme};
use gpui_interactions::{CARET_COLOR, SelectableLine, TextNavigation};

struct Document {
    panes: Vec<Vec<&'static str>>,
    pane_width: f32,
    navigation: Option<Rc<TextNavigation>>,
}

impl Render for Document {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let navigation = TextNavigation::new("navigation", 0, None, window, cx);
        self.navigation = Some(navigation.clone());
        let panes = self.panes.iter().enumerate().map(|(pane, lines)| {
            div()
                .id(("pane", pane))
                .flex()
                .flex_col()
                .w(px(self.pane_width))
                .flex_shrink_0()
                .children(lines.iter().enumerate().map(|(order, &text)| {
                    SelectableLine::new(navigation.clone(), pane, order as u64, text)
                }))
        });
        navigation
            .bind(div().id("document"))
            .font_family("Menlo")
            .text_size(px(13.))
            .line_height(px(20.))
            .child(TextSelectionLayer)
            .child(div().flex().children(panes))
    }
}

fn document(panes: &[&[&'static str]], pane_width: f32) -> (TestApp, TestAppWindow<Document>) {
    let mut app = TestApp::new();
    app.update(gpui_base::init);
    let panes = panes.iter().map(|lines| lines.to_vec()).collect();
    let mut window = app.open_window(|_, _| Document { panes, pane_width, navigation: None });
    window.draw();
    (app, window)
}

fn click(window: &mut TestAppWindow<Document>, x: f32, y: f32) {
    window.simulate_click(point(px(x), px(y)), MouseButton::Left);
    window.draw();
}

fn keys(window: &mut TestAppWindow<Document>, keys: &[&str]) {
    for key in keys {
        window.simulate_keystroke(key);
        window.draw();
    }
}

fn selected(window: &mut TestAppWindow<Document>) -> Option<String> {
    window.update(|doc, window, _| doc.navigation.as_ref().unwrap().selected_text(window))
}

fn caret(window: &mut TestAppWindow<Document>) -> Option<Bounds<ScaledPixels>> {
    window.update(|_, window, _| {
        window
            .painted_quads()
            .into_iter()
            .find(|quad| quad.background.as_solid() == Some(rgb(CARET_COLOR).into()))
            .map(|quad| quad.bounds)
    })
}

#[test]
fn shift_arrows_select_utf8_and_can_reverse_at_the_anchor() {
    let (_, mut window) = document(&[&["a中b"]], 120.);
    click(&mut window, 1., 10.);
    keys(&mut window, &["home", "right", "shift-right"]);
    assert_eq!(selected(&mut window).as_deref(), Some("中"));
    keys(&mut window, &["shift-right"]);
    assert_eq!(selected(&mut window).as_deref(), Some("中b"));
    keys(&mut window, &["shift-left", "shift-left"]);
    assert_eq!(selected(&mut window), None);
    keys(&mut window, &["shift-left"]);
    assert_eq!(selected(&mut window).as_deref(), Some("a"));
}

#[test]
fn up_and_down_collapse_to_document_order_endpoints() {
    let (_, mut window) = document(&[&["first", "second", "third"]], 120.);
    click(&mut window, 1., 10.);
    keys(&mut window, &["home", "right"]);
    let start = caret(&mut window).unwrap();
    keys(&mut window, &["shift-down", "shift-down"]);
    let end = caret(&mut window).unwrap();
    assert!(end.top() > start.top());
    assert_eq!(selected(&mut window).as_deref(), Some("irst\nsecond\nt"));
    keys(&mut window, &["up"]);
    assert_eq!(caret(&mut window), Some(start));
    assert_eq!(selected(&mut window), None);

    keys(&mut window, &["down", "down", "shift-up", "shift-up"]);
    assert_eq!(selected(&mut window).as_deref(), Some("irst\nsecond\nt"));
    keys(&mut window, &["down"]);
    assert_eq!(caret(&mut window), Some(end));
    assert_eq!(selected(&mut window), None);
}

#[test]
fn empty_rows_are_selected_but_the_next_lines_start_is_not_highlighted() {
    let (_, mut window) = document(&[&["one", "", "two"]], 120.);
    click(&mut window, 1., 10.);
    keys(&mut window, &["home", "shift-down", "shift-down"]);
    assert_eq!(selected(&mut window).as_deref(), Some("one\n\n"));
    let end = caret(&mut window).unwrap();
    window.update(|_, window, cx| {
        let color = Theme::global(cx).tokens.colors.selection;
        let mut highlights = window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background.as_solid() == Some(color));
        let text = highlights.next().unwrap().bounds;
        let blank = highlights.next().unwrap().bounds;
        assert!(text.top() < blank.top() && blank.top() < end.top());
        assert!(blank.size.width > px(0.).scale(window.scale_factor()));
        assert!(blank.size.width < text.size.width);
        assert!(highlights.next().is_none());
    });
}

#[test]
fn home_and_end_stop_at_visual_wrap_boundaries() {
    let row = "界界界界界界界界界界界界界界界界界界界界";
    let (_, mut window) = document(&[&[row]], 65.);
    click(&mut window, 1., 10.);
    keys(&mut window, &["home", "shift-end"]);
    let first = selected(&mut window).unwrap();
    assert!(!first.is_empty() && row.starts_with(&first) && first.len() < row.len());
    keys(&mut window, &["shift-down"]);
    let extended = selected(&mut window).unwrap();
    assert!(extended.starts_with(&first) && extended.len() > first.len());
    assert!(row.starts_with(&extended));
}

#[test]
fn selection_stays_in_the_focused_pane() {
    let (app, mut window) = document(&[&["other pane"], &["right", "last"]], 120.);
    click(&mut window, 121., 10.);
    keys(&mut window, &["home", "shift-down", "shift-end", "shift-down", "shift-right"]);
    assert_eq!(selected(&mut window).as_deref(), Some("right\nlast"));
    if app.read(|cx| cx.platform_info().is_mac()) {
        keys(&mut window, &["right", "cmd-shift-up"]);
        assert_eq!(selected(&mut window).as_deref(), Some("right\nlast"));
        keys(&mut window, &["left", "cmd-shift-down"]);
        assert_eq!(selected(&mut window).as_deref(), Some("right\nlast"));
    }
    click(&mut window, 1., 10.);
    assert_eq!(selected(&mut window), None);
}

#[test]
fn moving_the_caret_restarts_its_visible_phase() {
    let (app, mut window) = document(&[&["caret"]], 120.);
    click(&mut window, 1., 10.);
    let start = caret(&mut window).unwrap();
    let interval = app.read(|cx| Theme::global(cx).cursor_blink.interval().unwrap());
    app.run_until_parked();
    app.advance_clock(interval);
    window.draw();
    assert_eq!(caret(&mut window), None);
    keys(&mut window, &["right"]);
    let next = caret(&mut window).unwrap();
    assert!(next.left() > start.left());
    app.run_until_parked();
    app.advance_clock(interval);
    window.draw();
    assert_eq!(caret(&mut window), None);
    app.advance_clock(interval);
    window.draw();
    assert_eq!(caret(&mut window), Some(next));
}
