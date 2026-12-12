use std::{cell::Cell, path::PathBuf, rc::Rc};

use gitui_rs::git::{SyncAction, WorktreeAction, WorktreeArchive};
use gpui::{Context, Focusable, Window, div, prelude::*, px};
use gpui_component::{
    WindowExt,
    command::{Command, CommandItem, CommandState},
};

use super::{
    Update, Workspace,
    linked_worktrees::{SectionAction, action_label, worktree_label},
};

enum Choice {
    App(fn(&mut Workspace, &mut Window, &mut Context<Workspace>)),
    Sync(SyncAction),
    Section(SectionAction),
    Pick(WorktreeAction),
    Run(WorktreeAction, PathBuf),
    Restore(WorktreeArchive),
}

type Item = (String, Choice);

// Match command words so Move never selects Remove, nor Lock selects Unlock.
// Leave path and branch matching to the component's substring filter.
fn matches_command((label, choice): &Item, query: &str) -> bool {
    if query.is_empty() || matches!(choice, Choice::Run(..) | Choice::Restore(_)) {
        return true;
    }
    let label = label.to_lowercase();
    label.starts_with(query) || label.contains(&format!(" {query}"))
}

fn command_item((label, choice): &Item) -> CommandItem {
    let item = CommandItem::new().label(label.clone());
    let path = match choice {
        Choice::Run(_, path) => path.as_path(),
        Choice::Restore(archive) => archive.path(),
        _ => return item,
    };
    let path = gitui_rs::external_path(path).display().to_string();
    let label = label.clone();
    item.keywords([path.clone()]).child(move |_, _| {
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .items_center()
            .child(div().min_w_0().text_ellipsis().child(label.clone()))
            .child(div().flex_1().min_w_0().text_sm().text_ellipsis_start().child(path.clone()))
    })
}

impl Workspace {
    fn palette_commands(&self) -> Vec<Item> {
        use Choice::App;
        let mut items = vec![
            ("Open Repository…".into(), App(Self::choose)),
            ("Settings…".into(), App(|w, _, cx| w.open_settings(cx))),
        ];
        if !self.tabs.is_empty() {
            items.push((
                "Close Repository Tab".into(),
                App(|w, win, cx| w.close_tab(w.active, win, cx)),
            ));
        }
        let Some(tree) = self.tree() else { return items };
        items.extend([
            ("Refresh Repository".into(), App(|w, win, cx| w.update(Update::Refresh, win, cx))),
            ("Toggle Locations".into(), App(|w, _, cx| w.toggle_locations(cx))),
            ("Toggle Diff Layout".into(), App(|w, _, cx| w.toggle_diff_layout(cx))),
        ]);
        if self.sync_available() {
            for (label, action) in [
                ("Fetch", SyncAction::Fetch),
                ("Pull", SyncAction::Pull),
                ("Push", SyncAction::Push),
            ] {
                if tree.catalog.sync.allows(action) {
                    items.push((label.into(), Choice::Sync(action)));
                }
            }
        }
        let Some(list) = &tree.catalog.worktrees else { return items };
        for action in SectionAction::available(list) {
            items.push((action.label().into(), Choice::Section(action)));
        }
        let mut actions = Vec::new();
        for entry in &list.entries {
            for action in self.row_actions(entry, entry.path == tree.repo.root()) {
                if !actions.contains(&action) {
                    actions.push(action);
                    items.push((format!("{}…", action_label(action)), Choice::Pick(action)));
                }
            }
        }
        items
    }

    fn worktree_targets(&self, action: WorktreeAction) -> Vec<Item> {
        let Some(tree) = self.tree() else { return Vec::new() };
        let Some(list) = &tree.catalog.worktrees else { return Vec::new() };
        list.entries
            .iter()
            .filter_map(|entry| {
                let current = entry.path == tree.repo.root();
                self.row_actions(entry, current).contains(&action).then(|| {
                    (worktree_label(entry, current), Choice::Run(action, entry.path.clone()))
                })
            })
            .collect()
    }

    pub(super) fn choose_archive(
        &self,
        archives: &[WorktreeArchive],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = archives
            .iter()
            .map(|archive| {
                let date = chrono::DateTime::<chrono::Local>::from(archive.modified());
                let name = gitui_rs::ui::repo_name(archive.path());
                let label = format!("{name} · {}", date.format("%Y-%m-%d %H:%M:%S"));
                (label, Choice::Restore(archive.clone()))
            })
            .collect();
        self.open_palette("Restore Worktree Registration", items, window, cx);
    }

    fn select_command(&mut self, choice: &Choice, window: &mut Window, cx: &mut Context<Self>) {
        match choice {
            Choice::App(run) => run(self, window, cx),
            Choice::Sync(action) => self.sync(*action, window, cx),
            Choice::Section(action) => self.worktree_section_action(*action, window, cx),
            Choice::Restore(archive) => self.confirm_restore(archive.clone(), window, cx),
            Choice::Pick(action) => {
                self.open_palette(action_label(*action), self.worktree_targets(*action), window, cx)
            }
            Choice::Run(action, path) => {
                if let Some(tree) = self.tree() {
                    self.worktree_action(tree.repo.clone(), path.clone(), *action, window, cx);
                }
            }
        }
    }

    pub(super) fn show_command_palette(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.busy && !window.has_active_dialog(cx) {
            self.open_palette("Command Palette", self.palette_commands(), window, cx);
        }
    }

    fn open_palette(
        &self,
        title: &'static str,
        items: Vec<Item>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if items.is_empty() {
            return;
        }
        let tab = self.tabs.get(self.active).map(|tab| tab.id);
        let choices = Rc::new(items);
        let workspace = cx.weak_entity();
        let state = cx.new(|cx| CommandState::new(window, cx));
        let initial_focus = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                state.read(cx).focus_handle(cx).focus(window, cx);
            }
            let query = state.read(cx).query(cx).to_lowercase();
            let rows: Vec<_> =
                (0..choices.len()).filter(|&i| matches_command(&choices[i], &query)).collect();
            let command = Command::new(&state)
                .placeholder(title)
                .items(rows.iter().map(|&i| command_item(&choices[i])))
                .on_query(|_, window, _| window.refresh());
            let (choices, workspace) = (choices.clone(), workspace.clone());
            let command = command.on_confirm(move |index, window, cx| {
                let Some(&row) = rows.get(index.row) else { return };
                let choice = &choices[row].1;
                window.close_dialog(cx);
                let _ = workspace.update(cx, |this, cx| {
                    if !this.busy && tab == this.tabs.get(this.active).map(|tab| tab.id) {
                        this.select_command(choice, window, cx);
                    }
                });
            });
            dialog.w(px(560.)).close_button(false).child(command)
        });
    }
}
