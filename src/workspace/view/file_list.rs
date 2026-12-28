mod folders;
mod tree;

#[cfg(test)]
#[path = "../../../tests/workspace/file_list.rs"]
mod tests;

use std::sync::{Arc, Weak};

use gitui_rs::{
    git::{Area, ChangedFile, LineStats, Status},
    settings::{DEFAULT_FILE_ROW_HEIGHT, total_lines},
    ui::FileDirection,
};
use gpui::{
    Context, Div, KeyDownEvent, ListAlignment, ListOffset, ListState, Pixels, Window, div, list,
    prelude::*, px, rgb,
};

use super::{PANE_TOP_INSET, PAPER, Page, Workspace, Worktree, column, notice};
use folders::{Folder, FolderRow, Layout};
use tree::Columns;

struct GroupRow {
    area: Option<Area>,
    count: usize,
    lines: Option<LineStats>,
}

enum Row {
    Group(GroupRow),
    Folder(FolderRow),
    File(usize, usize),
}

impl Row {
    fn file_index(&self) -> Option<usize> {
        match self {
            Self::File(index, _) => Some(*index),
            _ => None,
        }
    }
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
            (Self::Commit(files), Page::Commit(_) | Page::Compare { .. }) => {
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
    row_height: Pixels,
    count_svg_lines: bool,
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
            row_height: px(DEFAULT_FILE_ROW_HEIGHT as f32),
            count_svg_lines: false,
        }
    }

    pub(super) fn tree_view(&self) -> bool {
        self.layout.enabled
    }

    pub(super) fn sync(&mut self, tree: &Worktree, count_svg_lines: bool, row_height: Pixels) {
        if !self.visible {
            return;
        }
        if self.count_svg_lines != count_svg_lines
            || !self.source.as_ref().is_some_and(|source| source.matches(tree))
        {
            self.count_svg_lines = count_svg_lines;
            self.rebuild_rows(tree);
        } else if self.row_height == row_height {
            return;
        }
        self.row_height = row_height;
        let anchor = self.state.logical_scroll_top();
        self.state.reset_with_uniform_height(self.rows.len(), row_height);
        self.state.scroll_to(anchor);
    }

    fn append_group<'a>(
        &mut self,
        area: Option<Area>,
        files: impl ExactSizeIterator<Item = (usize, &'a ChangedFile)> + Clone,
    ) {
        let count = files.len();
        if count == 0 {
            return;
        }
        let lines = total_lines(files.clone().map(|(_, file)| file), self.count_svg_lines);
        self.columns.include(lines, count);
        self.rows.push(Row::Group(GroupRow { area, count, lines }));
        self.layout.append_files(area, files, self.count_svg_lines, &mut self.rows);
    }

    fn rebuild_rows(&mut self, tree: &Worktree) {
        self.rows.clear();
        self.columns = Columns::default();
        self.source = Some(match tree.page {
            Page::Working => {
                let status = &tree.catalog.status;
                for group in status.groups() {
                    let files = group.indices.iter().map(|&i| (i, &status.changes[i].file));
                    self.append_group(Some(group.area), files);
                }
                Source::Working(Arc::downgrade(status))
            }
            Page::Commit(_) | Page::Compare { .. } => {
                self.append_group(None, tree.commit_files.iter().enumerate());
                Source::Commit(Arc::downgrade(&tree.commit_files))
            }
        });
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

    fn file_row(&self, index: usize) -> Option<usize> {
        self.rows.iter().position(|row| row.file_index() == Some(index))
    }

    fn adjacent_file(&self, active: Option<usize>, direction: FileDirection) -> Option<usize> {
        let current = active.and_then(|index| self.file_row(index));
        match direction {
            FileDirection::Previous => self.rows[..current.unwrap_or(self.rows.len())]
                .iter()
                .rev()
                .find_map(Row::file_index),
            FileDirection::Next => {
                self.rows[current.map_or(0, |i| i + 1)..].iter().find_map(Row::file_index)
            }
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
        self.sync(tree, self.count_svg_lines, self.row_height);
        if let Some(row) = self.file_row(index) {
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

    fn files_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.modifiers != Default::default() || !self.files_focus.is_focused(window) {
            return;
        }
        let direction = match event.keystroke.key.as_str() {
            "up" => FileDirection::Previous,
            "down" => FileDirection::Next,
            _ => return,
        };
        cx.stop_propagation();
        let Some(tab) = self.tab_mut() else { return };
        let active = tab.tree.detail_file.or(tab.tree.file_selection.active());
        if let Some(index) = tab.files.adjacent_file(active, direction) {
            tab.files.reveal(&tab.tree, index);
            self.reveal_change(index, window, cx);
        }
    }

    pub(super) fn file_list(&self, cx: &Context<Self>) -> Div {
        let files = &self.tab().unwrap().files;
        let pane = column().flex_1().min_h_0().pt(PANE_TOP_INSET).bg(rgb(PAPER));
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
                .track_focus(&self.files_focus)
                .on_key_down(cx.listener(Self::files_key_down))
                .group("files-pane")
                .flex_1()
                .min_h_0()
                .child(rows.flex_1().min_h_0()),
        )
    }
}
