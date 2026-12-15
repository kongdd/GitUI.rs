#[cfg(test)]
#[path = "../../../tests/workspace/summary.rs"]
mod tests;

use std::ops::{Range, RangeInclusive};

use gitui_rs::{
    git::{ChangeGroup, Status},
    settings::Settings,
    ui::pinned_file_top,
};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Canvas, Context, Div, ListAlignment, ListOffset,
    ListState, Pixels, Stateful, Window, canvas, div, list, point, prelude::*, px,
};

use super::{
    CHIP_FONT_SIZE, CHIP_PADDING, Page, Workspace, Worktree,
    changes::{compact_group, group_height},
    column,
    files::FILE_ROW_HEIGHT,
    history::commit_header,
    line_count_labels,
};

pub(in crate::workspace) struct Summary {
    rows: Vec<Row>,
    file_rows: Vec<usize>,
    sticky_rows: Vec<usize>,
    state: ListState,
}

enum Row {
    Commit(usize),
    ChangedFiles,
    Group(ChangeGroup),
    File(usize),
}

impl Row {
    fn sticky_height(&self, compact: bool) -> f32 {
        match self {
            Self::Group(group) => group_height(compact_group(group.area, compact)),
            Self::ChangedFiles => group_height(false),
            _ => unreachable!("not a sticky section"),
        }
    }
}

impl Summary {
    pub(in crate::workspace) fn new(tree: &Worktree) -> Self {
        let mut rows = Vec::new();
        let mut sticky_rows = Vec::new();
        match tree.page {
            Page::Working => {
                for group in tree.catalog.status.groups() {
                    let header = rows.len();
                    sticky_rows.push(header);
                    rows.extend(group.indices.iter().copied().map(Row::File));
                    rows.insert(header, Row::Group(group));
                }
            }
            Page::Commit(index) => {
                rows.push(Row::Commit(index));
                let count = tree.file_count();
                if count > 0 {
                    sticky_rows.push(rows.len());
                    rows.push(Row::ChangedFiles);
                    rows.extend((0..count).map(Row::File));
                }
            }
        }
        let mut file_rows = vec![0; tree.file_count()];
        for (row, entry) in rows.iter().enumerate() {
            if let Row::File(index) = entry {
                file_rows[*index] = row;
            }
        }
        let state = ListState::new(rows.len(), ListAlignment::Top, px(100.));
        Self { rows, file_rows, sticky_rows, state }
    }

    pub(in crate::workspace) fn refresh_working(
        &mut self,
        tree: &Worktree,
        remapped_rows: Option<&[Option<usize>]>,
    ) {
        let Some(rows) = remapped_rows else {
            for (&row, group) in self.sticky_rows.iter().zip(tree.catalog.status.groups()) {
                self.rows[row] = Row::Group(group);
            }
            return;
        };
        let next = Self::new(tree);
        self.carry_scroll_to(&next, rows);
        *self = next;
    }

    pub(in crate::workspace) fn carry_scroll_to(&self, next: &Self, rows: &[Option<usize>]) {
        let mut file_rows = vec![None; self.file_rows.len()];
        for (new, &old) in rows.iter().enumerate() {
            if let Some(old) = old {
                file_rows[old] = Some(next.file_rows[new]);
            }
        }
        let mut top = self.scroll_anchor();
        let start = top.item_ix.min(self.rows.len());
        let anchor = (start..self.rows.len()).chain((0..start).rev()).find_map(|old| {
            let new = match &self.rows[old] {
                Row::File(index) => file_rows[*index],
                Row::Group(group) => next.sticky_rows.iter().copied().find(
                    |&row| matches!(&next.rows[row], Row::Group(other) if other.area == group.area),
                ),
                _ => None,
            }?;
            Some((old, new))
        });
        if let Some((old, new)) = anchor {
            if old != top.item_ix {
                top.offset_in_item = px(0.);
            }
            top.item_ix = new;
            next.scroll_to(top);
        }
    }

    fn visible_files(&self) -> impl Iterator<Item = usize> + '_ {
        let viewport = self.state.viewport_bounds();
        let first = self.state.logical_scroll_top().item_ix;
        (first..self.rows.len())
            .map_while(|row| Some((row, self.state.bounds_for_item(row)?)))
            .take_while(move |(_, item)| {
                viewport.size.height > px(0.) && item.top() < viewport.bottom()
            })
            .filter_map(move |(row, item)| match self.rows[row] {
                Row::File(index) if item.bottom() > viewport.top() => Some(index),
                _ => None,
            })
    }

    fn section_at(&self, row: usize) -> Option<Range<usize>> {
        let next = self.sticky_rows.partition_point(|&header| header <= row);
        let header = self.sticky_rows[next.checked_sub(1)?];
        let end = self.sticky_rows.get(next).copied().unwrap_or(self.rows.len());
        Some(header..end)
    }

    fn pinned_file(
        &self,
        bounds: Bounds<Pixels>,
        compact: bool,
    ) -> Option<(usize, Pixels, Pixels)> {
        let first = self.state.logical_scroll_top().item_ix;
        let section = self.section_at(first)?;
        let pin = bounds.top() + px(self.rows[section.start].sticky_height(compact));
        if pin >= bounds.bottom() {
            return None;
        }
        for row in first.max(section.start + 1)..section.end {
            let item = self.state.bounds_for_item(row)?;
            if item.bottom() <= pin {
                continue;
            }
            let Row::File(index) = self.rows[row] else {
                return None;
            };
            let y = pinned_file_top(
                item.top().into(),
                item.bottom().into(),
                pin.into(),
                FILE_ROW_HEIGHT,
            )?;
            return Some((index, px(y), pin));
        }
        None
    }

    pub(in crate::workspace) fn file_row(&self, index: usize) -> usize {
        self.file_rows[index]
    }

    pub(in crate::workspace) fn files_in(
        &self,
        rows: RangeInclusive<usize>,
    ) -> impl Iterator<Item = usize> + '_ {
        self.rows[rows].iter().filter_map(|row| match row {
            Row::File(index) => Some(*index),
            _ => None,
        })
    }

    pub(in crate::workspace) fn reveal(&self, index: usize, compact: bool) {
        let row = self.file_row(index);
        let Some(section) = self.section_at(row) else { return };
        let height = self.rows[section.start].sticky_height(compact);
        self.scroll_to(ListOffset { item_ix: row, offset_in_item: -px(height) });
    }

    pub(in crate::workspace) fn align_file(&self, index: usize, y: Pixels) {
        if let Some(item) = self.state.bounds_for_item(self.file_rows[index]) {
            self.state.scroll_by(item.top() - y);
        }
    }

    pub(in crate::workspace) fn scroll_anchor(&self) -> ListOffset {
        self.state.logical_scroll_top()
    }

    pub(in crate::workspace) fn scroll_to(&self, anchor: ListOffset) {
        self.state.scroll_to(anchor);
    }

    pub(in crate::workspace) fn remeasure(&self) {
        self.state.remeasure();
    }

    fn line_count_width(
        &self,
        status: &Status,
        settings: &Settings,
        window: &Window,
    ) -> Option<Pixels> {
        let style = window.text_style();
        self.sticky_rows
            .iter()
            .filter_map(|&row| match &self.rows[row] {
                Row::Group(group) => settings.group_lines(status, group),
                _ => None,
            })
            .flat_map(line_count_labels)
            .map(|label| {
                let run = style.to_run(label.len());
                window.text_system().shape_line(label, CHIP_FONT_SIZE, &[run], None).width
            })
            .max()
            .map(|width| width.ceil() + CHIP_PADDING * 2.)
    }

    pub(in crate::workspace) fn remeasure_file(&self, index: usize) {
        let row = self.file_rows[index];
        self.state.remeasure_items(row..row + 1);
    }
}

impl Workspace {
    pub(super) fn summary(&self, compact: bool, window: &Window, cx: &Context<Self>) -> Div {
        let tab = self.tab().unwrap();
        let summary = &tab.summary;
        let line_count_width =
            summary.line_count_width(&tab.tree.catalog.status, &self.settings, window);
        let workspace = cx.weak_entity();
        let pinned = sticky_layer(move |bounds, cx| {
            workspace
                .update(cx, |this, cx| {
                    // Measurement also visits off-screen rows; use the laid-out viewport.
                    let tab = this.tab()?;
                    this.request_previews(tab.summary.visible_files(), cx);
                    this.pinned_header(bounds, compact, cx)
                })
                .ok()?
        });
        let workspace = cx.weak_entity();
        let files = list(summary.state.clone(), move |index, window, cx| {
            workspace
                .update(cx, |this, cx| this.summary_row(index, compact, window, cx))
                .unwrap_or_else(|_| div().into_any_element())
        })
        .flex_1()
        .min_h_0()
        .pb_2();

        column()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .child(files)
            .child(pinned)
            .children(summary.sticky_rows.iter().enumerate().map(|(index, &row)| {
                let control = match &summary.rows[row] {
                    Row::Group(group) => {
                        self.change_header(group, row, compact, line_count_width, cx)
                    }
                    Row::ChangedFiles => self.changed_files_header(&tab.tree, row, cx),
                    _ => unreachable!("not a sticky section"),
                };
                sticky_row(
                    summary.state.clone(),
                    row,
                    summary.sticky_rows.get(index + 1).copied(),
                    px(summary.rows[row].sticky_height(compact)),
                    control,
                )
            }))
    }

    fn pinned_header(
        &self,
        bounds: Bounds<Pixels>,
        compact: bool,
        cx: &Context<Self>,
    ) -> Option<(Pixels, Div)> {
        let tab = self.tab()?;
        let (index, y, pin) = tab.summary.pinned_file(bounds, compact)?;
        if !tab.tree.previews.is_expanded(index) {
            return None;
        }
        Some((y, div().child(self.file_header(&tab.tree, index, Some(pin), cx))))
    }

    pub(super) fn toggle_group_diffs(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_mut() else {
            return;
        };
        if let Some(Row::Group(group)) = tab.summary.rows.get(row) {
            tab.tree.previews.toggle_group(&group.indices);
            tab.summary.remeasure();
            cx.notify();
        }
    }

    fn summary_row(
        &self,
        index: usize,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tab = self.tab().unwrap();
        let tree = &tab.tree;
        match tab.summary.rows[index] {
            Row::Commit(index) => {
                let lines = self.settings.total_lines(tree.commit_files.iter());
                commit_header(&tree.catalog.commits[index], tree, lines, window, cx)
                    .into_any_element()
            }
            Row::ChangedFiles | Row::Group(_) => {
                div().h(px(tab.summary.rows[index].sticky_height(compact))).into_any_element()
            }
            Row::File(index) => div().child(self.file(tree, index, window, cx)).into_any_element(),
        }
    }
}

fn sticky_row(
    state: ListState,
    row: usize,
    next: Option<usize>,
    height: Pixels,
    control: Stateful<Div>,
) -> Canvas<Option<AnyElement>> {
    sticky_layer(move |bounds, _| {
        let first = state.logical_scroll_top().item_ix;
        if next.is_some_and(|next| next < first) {
            return None;
        }
        let top = bounds.top();
        let mut y = if row < first { top } else { state.bounds_for_item(row)?.top().max(top) };
        if let Some(next) = next.and_then(|index| state.bounds_for_item(index)) {
            y = y.min(next.top() - height);
        }
        (y + height > top).then_some((y, control))
    })
}

fn sticky_layer<E: IntoElement + Styled>(
    place: impl FnOnce(Bounds<Pixels>, &mut App) -> Option<(Pixels, E)> + 'static,
) -> Canvas<Option<AnyElement>> {
    // Prepaint after the list so the overlay uses the current row bounds.
    canvas(
        move |bounds, window, cx| {
            let (y, control) = place(bounds, cx)?;
            if y >= bounds.bottom() {
                return None;
            }
            let mut control = control.w(bounds.size.width).into_any_element();
            control.prepaint_as_root(
                point(bounds.left(), y),
                AvailableSpace::min_size(),
                window,
                cx,
            );
            Some(control)
        },
        |_, control, window, cx| {
            if let Some(mut control) = control {
                control.paint(window, cx);
            }
        },
    )
    .absolute()
    .inset_0()
}
