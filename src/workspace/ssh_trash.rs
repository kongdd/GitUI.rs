use std::sync::Arc;

use gitui_rs::git::RemoteTrashEntry;
use gpui::{Context, EntityId, WeakEntity, Window, div, prelude::*, px};
use gpui_component::{WindowExt as _, button::Button};

use super::Workspace;

impl Workspace {
    pub(super) fn open_ssh_trash(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tab().filter(|tab| !tab.tree.repo.is_local()) else { return };
        let tab_id = tab.message.entity_id();
        let repo = tab.tree.repo.clone();
        let workspace = cx.weak_entity();
        self.run_command(
            "Read SSH Trash",
            window,
            cx,
            move || repo.remote_trash_entries(),
            move |_, entries, window, cx| {
                let entries: Vec<_> = entries.into_iter().map(Arc::new).collect();
                window.open_dialog(cx, move |dialog, _, _| {
                    let list = div().id("ssh-trash-entries").max_h(px(380.)).overflow_y_scroll();
                    dialog.title("SSH Trash").w(px(520.)).child(
                        list.when(entries.is_empty(), |list| list.child("No files in SSH Trash."))
                            .children(
                                entries.iter().map(|entry| backup_row(entry, &workspace, tab_id)),
                            ),
                    )
                });
            },
        );
    }

    fn restore_ssh_trash(
        &mut self,
        tab_id: EntityId,
        entry: Arc<RemoteTrashEntry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.tab().is_none_or(|tab| tab.message.entity_id() != tab_id) {
            return;
        }
        window.close_dialog(cx);
        self.mutate_worktree("Restore from SSH Trash", window, cx, move |repo| {
            repo.restore_remote_trash(&entry)
        });
    }
}

fn backup_row(
    entry: &Arc<RemoteTrashEntry>,
    workspace: &WeakEntity<Workspace>,
    tab_id: EntityId,
) -> gpui::Div {
    let id = entry.id().to_string_lossy().into_owned();
    let path = entry.path().to_string_lossy().into_owned();
    let (workspace, entry) = (workspace.clone(), entry.clone());
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .py_1()
        .child(div().min_w_0().text_ellipsis().child(path).child(div().text_xs().child(id.clone())))
        .child(Button::new(id).label("Restore").on_click(move |_, window, cx| {
            let _ = workspace.update(cx, |this, cx| {
                this.restore_ssh_trash(tab_id, entry.clone(), window, cx);
            });
        }))
}
