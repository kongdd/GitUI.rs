mod folders;
mod tree;

#[cfg(test)]
#[path = "../../../tests/workspace/file_list.rs"]
mod tests;

use std::sync::{Arc, Weak};

use gitui_rs::git::{ChangeGroup, ChangedFile, Status};
use gpui::{Context, Div, ListAlignment, ListOffset, ListState, div, list, prelude::*, px, rgb};

use super::{PAPER, Page, Workspace, Worktree, column, notice};
use folders::{Folder, FolderRow, Layout};
use tree::{Columns, HEIGHT};

enum Row {
    Group(ChangeGroup),
    Folder(FolderRow),
    File(usize, usize),
}

// Status and commit files are immutable snapshots, replaced even for stats-only updates.
enum Source {
    Working(Weak<Status>),
    Commit(Weak<[ChangedFile]>),
}

impl Source {
    fn matches(&self, tree: &Worktree) -> bool {
        match (self, tree.page) {
            (Self::Working(status), Page::Working) => {
                status.ptr_eq(&Arc::downgrade(&tree.catalog.status))
            }
            (Self::Commit(files), Page::Commit(_)) => {
                files.ptr_eq(&Arc::downgrade(&tree.commit_files))
            }
            _ => false,
        }
    }
}

pub(in crate::workspace) struct FileList {
    pub(super) visible: bool,
    pending_reveal: bool,
    layout: Layout,
    source: Option<Source>,
    rows: Vec<Row>,
    state: ListState,
    columns: Columns,
}

impl FileList {
    pub(in crate::workspace) fn new(enabled: bool) -> Self {
        Self {
            visible: false,
            pending_reveal: false,
            layout: Layout { enabled, ..Layout::default() },
            source: None,
            rows: Vec::new(),
            state: ListState::new(0, ListAlignment::Top, px(48.)),
            columns: Columns::default(),
        }
    }

    pub(super) fn tree_view(&self) -> bool {
        self.layout.enabled
    }

    pub(super) fn sync(&mut self, tree: &Worktree) {
        if !self.visible || self.source.as_ref().is_some_and(|source| source.matches(tree)) {
            return;
        }
        self.rows.clear();
        self.columns = Columns::default();
        self.source = Some(match tree.page {
            Page::Working => {
                for group in tree.catalog.status.groups() {
                    self.columns.include(group.lines, group.indices.len());
                    let header = self.rows.len();
                    self.layout.append(&group, &tree.catalog.status.changes, &mut self.rows);
                    self.rows.insert(header, Row::Group(group));
                }
                Source::Working(Arc::downgrade(&tree.catalog.status))
            }
            Page::Commit(_) => {
                self.columns.include(tree.commit_totals(), 0);
                self.layout.append_files(
                    None,
                    tree.commit_files.iter().enumerate(),
                    &mut self.rows,
                );
                Source::Commit(Arc::downgrade(&tree.commit_files))
            }
        });
        let anchor = self.state.logical_scroll_top();
        self.state.reset_with_uniform_height(self.rows.len(), px(HEIGHT));
        self.state.scroll_to(anchor);
    }

    pub(super) fn set_visible(&mut self, visible: bool, tree: &Worktree) {
        self.visible = visible;
        if visible
            && std::mem::take(&mut self.pending_reveal)
            && let Some(index) = tree.detail_file.or(tree.file_selection.active())
        {
            self.reveal(tree, index);
        }
    }

    pub(in crate::workspace) fn reveal(&mut self, tree: &Worktree, index: usize) {
        if !self.visible {
            // Resolve the active file after any intervening status refresh.
            self.pending_reveal = true;
            return;
        }
        let (file, change) = tree.file(index);
        let area = change.map(|change| change.area);
        let collapsed = &mut self.layout.collapsed;
        let before = collapsed.len();
        collapsed.retain(|folder| folder.area != area || !file.path.starts_with(&folder.path));
        if before != collapsed.len() {
            self.source = None;
        }
        self.sync(tree);
        if let Some(row) =
            self.rows.iter().position(|row| matches!(row, Row::File(i, _) if *i == index))
        {
            // Distant rows may not have been measured yet. Anchor by index in that case.
            if self.state.bounds_for_item(row).is_some() {
                self.state.scroll_to_reveal_item(row);
            } else {
                self.state.scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.) });
            }
        }
    }
}

impl Workspace {
    pub(super) fn toggle_tree_view(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active).and_then(|tab| tab.loaded_mut()) else {
            return;
        };
        tab.files.layout.enabled = self.settings.toggle_tree_view(&tab.tree.repo);
        tab.files.source = None;
        self.settings_dirty = true;
        self.save_settings(cx);
        cx.notify();
    }

    fn toggle_folder(&mut self, folder: Folder, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_mut() else { return };
        let collapsed = &mut tab.files.layout.collapsed;
        if !collapsed.remove(&folder) {
            collapsed.insert(folder);
        }
        tab.files.source = None;
        cx.notify();
    }

    pub(super) fn file_list(&self, cx: &Context<Self>) -> Div {
        let files = &self.tab().unwrap().files;
        let pane = column().flex_1().min_h_0().bg(rgb(PAPER));
        if files.rows.is_empty() {
            return pane.child(notice("No changes"));
        }
        let workspace = cx.weak_entity();
        let rows = list(files.state.clone(), move |index, _, cx| {
            workspace
                .update(cx, |this, cx| {
                    let tab = this.tab()?;
                    let row = match tab.files.rows.get(index)? {
                        Row::Group(group) => this.tree_group(index, group, cx),
                        Row::Folder(folder) => this.folder_row(index, folder, cx),
                        Row::File(i, depth) => this.tree_file(*i, *depth, cx),
                    };
                    Some(row.into_any_element())
                })
                .ok()
                .flatten()
                .unwrap_or_else(|| div().into_any_element())
        });
        pane.child(
            column()
                .id("files-pane")
                .group("files-pane")
                .flex_1()
                .min_h_0()
                .child(rows.flex_1().min_h_0()),
        )
    }
}
