use gpui::{AnyElement, SharedString, div, prelude::*, px};
use gpui_component::menu::PopupMenuItem;

/// A 13 px menu item, keeping its accessible label separate from the icon.
pub fn compact_menu_item(
    label: impl Into<SharedString>,
    icon: impl Fn() -> Option<AnyElement> + 'static,
) -> PopupMenuItem {
    let label = label.into();
    PopupMenuItem::element({
        let label = label.clone();
        move |_, _| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(13.))
                .children(icon())
                .child(label.clone())
        }
    })
    .accessibility_label(label)
}
