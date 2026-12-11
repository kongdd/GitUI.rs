use std::path::Path;

use gitui_rs::{
    git::ChangedFile,
    patch::ReviewLocation,
    repository_app::{ReviewEditor, ReviewTarget},
};
use gpui::{ClipboardItem, IntoElement, WeakEntity};
use gpui_component::menu::{PopupMenu, PopupMenuItem};
use gpui_interactions::compact_menu_item;

use super::{Workspace, apps::editor_icon};

pub(super) struct ReviewMenu {
    pub workspace: WeakEntity<Workspace>,
    pub target: Option<ReviewTarget>,
    pub file: ChangedFile,
}

impl ReviewMenu {
    pub(super) fn build(
        &self,
        mut menu: PopupMenu,
        location: ReviewLocation,
        busy: bool,
    ) -> PopupMenu {
        let file = &self.file;
        if let Some(target) = self.target.as_ref().filter(|target| target.is_available()) {
            for (editor, label) in
                [(ReviewEditor::VsCode, "Open in VS Code"), (ReviewEditor::Zed, "Open in Zed")]
            {
                let workspace = self.workspace.clone();
                let target = target.clone();
                let item =
                    compact_menu_item(label, move || Some(editor_icon(editor).into_any_element()));
                menu = menu.item(item.disabled(busy).on_click(move |_, window, cx| {
                    let target = target.clone();
                    let _ = workspace.update(cx, |this, cx| {
                        this.run(
                            window,
                            cx,
                            move || target.open(editor, location.editor_line),
                            |_, (), _, _| {},
                        );
                    });
                }));
            }
            menu = menu.separator();
        }
        let path = if location.old_path {
            file.old_path.as_ref().unwrap_or(&file.path)
        } else {
            &file.path
        };
        menu =
            menu.item(copy_item("Copy Chunk Address", address(path, location.start, location.end)));
        if let Some(line) = location.line {
            menu = menu.item(copy_item("Copy Line Address", address(path, line, line)));
        }
        menu
    }
}

fn address(path: &Path, start: usize, end: usize) -> String {
    let path = path.display();
    if start == end { format!("{path}:{start}") } else { format!("{path}:{start}-{end}") }
}

fn copy_item(label: &'static str, address: String) -> PopupMenuItem {
    compact_menu_item(label, || None).on_click(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(address.clone()));
    })
}
