use std::{cell::Cell, rc::Rc};

use gpui::{TestApp, div, prelude::*};
use gpui_component::menu::PopupMenuItem;
use gpui_interactions::compact_menu_item;

#[test]
fn compact_item_keeps_its_accessible_name_with_or_without_an_icon() {
    let mut app = TestApp::new();
    let mut window = app.open_window(|_, _| gpui::Empty);
    for with_icon in [false, true] {
        let rendered = Rc::new(Cell::new(false));
        let item = compact_menu_item("Copy line", {
            let rendered = rendered.clone();
            move || {
                rendered.set(true);
                with_icon.then(|| div().into_any_element())
            }
        });
        let PopupMenuItem::ElementItem { accessibility_label, render, .. } = item else {
            panic!("expected a custom menu item");
        };
        assert_eq!(accessibility_label.as_deref(), Some("Copy line"));
        assert!(!rendered.get());
        window.update(|_, window, cx| {
            render(window, cx);
        });
        assert!(rendered.get());
    }
}
