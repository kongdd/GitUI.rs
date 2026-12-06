use gitui_rs::{chrome::pinned_file_top, git::ChangeGroup};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Canvas, Context, Div, FontWeight, ListAlignment,
    ListState, Pixels, Stateful, Window, canvas, div, list, point, prelude::*, px,
};

use super::{
    CHIP_FONT_SIZE, CHIP_PADDING, Page, Workspace, Worktree,
    changes::group_height,
    chip, column,
    files::{EXPAND_CONTROL_HEIGHT, file_header_height},
    history::commit_header,
    line_count_labels, row,
};

pub(in crate::workspace) struct Summary {
    rows: Vec<Row>,
    file_rows: Vec<usize>,
    sticky_rows: Vec<usize>,
    state: ListState,
}

enum Row {
    Commit(usize),
    ChangedFiles(usize),
    Group(ChangeGroup),
    Expand,
    File(usize),
}

fn section(title: &'static str, count: usize) -> Div {
    row()
        .h(px(30.))
        .px_5()
        .gap_2()
        .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(title))
        .child(chip(count.to_string()))
}

impl Row {
    fn sticky_height(&self, compact: bool) -> f32 {
        match self {
            Self::Group(group) => group_height(group.area, compact),
            Self::Expand => EXPAND_CONTROL_HEIGHT,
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
                    rows.push(Row::ChangedFiles(count));
                    sticky_rows.push(rows.len());
                    rows.push(Row::Expand);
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

    fn pinned_file(
        &self,
        bounds: Bounds<Pixels>,
        compact: bool,
        height: f32,
    ) -> Option<(usize, Pixels, Pixels)> {
        let first = self.state.logical_scroll_top().item_ix;
        let section = self.sticky_rows.partition_point(|&row| row <= first);
        let header = *self.sticky_rows.get(section.checked_sub(1)?)?;
        let end = self.sticky_rows.get(section).copied().unwrap_or(self.rows.len());
        let pin = bounds.top() + px(self.rows[header].sticky_height(compact));
        if pin >= bounds.bottom() {
            return None;
        }
        for row in first.max(header + 1)..end {
            let item = self.state.bounds_for_item(row)?;
            if item.bottom() <= pin {
                continue;
            }
            let Row::File(index) = self.rows[row] else {
                return None;
            };
            let y = pinned_file_top(item.top().into(), item.bottom().into(), pin.into(), height)?;
            return Some((index, px(y), pin));
        }
        None
    }

    pub(in crate::workspace) fn align_file(&self, index: usize, y: Pixels) {
        if let Some(item) = self.state.bounds_for_item(self.file_rows[index]) {
            self.state.scroll_by(item.top() - y);
        }
    }

    pub(in crate::workspace) fn remeasure(&self) {
        self.state.remeasure();
    }

    fn line_count_width(&self, window: &Window) -> Option<Pixels> {
        let style = window.text_style();
        self.sticky_rows
            .iter()
            .filter_map(|&row| match &self.rows[row] {
                Row::Group(group) => group.lines,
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
        let tab = &self.tabs[self.active];
        let summary = &tab.summary;
        let line_count_width = summary.line_count_width(window);
        let workspace = cx.weak_entity();
        let pinned = sticky_layer(move |bounds, cx| {
            workspace.update(cx, |this, cx| this.pinned_header(bounds, compact, cx)).ok()?
        });
        let workspace = cx.weak_entity();
        let files = list(summary.state.clone(), move |index, _, cx| {
            workspace
                .update(cx, |this, cx| this.summary_row(index, compact, cx))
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
                    _ => self.expand_control(&tab.tree, cx),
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
        let working = tab.tree.page == Page::Working;
        let (index, y, pin) =
            tab.summary.pinned_file(bounds, compact, file_header_height(working))?;
        if !tab.tree.previews.is_expanded(index) {
            return None;
        }
        let header = div().when(!working, |row| row.px_3()).child(self.file_header(
            &tab.tree,
            index,
            Some(pin),
            cx,
        ));
        Some((y, header))
    }

    pub(super) fn toggle_group_diffs(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if let Some(Row::Group(group)) = tab.summary.rows.get(row) {
            tab.tree.previews.toggle_group(&group.indices);
            tab.summary.remeasure();
            cx.notify();
        }
    }

    fn summary_row(&self, index: usize, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let tab = &self.tabs[self.active];
        let tree = &tab.tree;
        match tab.summary.rows[index] {
            Row::Commit(index) => {
                commit_header(&tree.catalog.commits[index], tree).into_any_element()
            }
            Row::ChangedFiles(count) => section("Changed Files", count).into_any_element(),
            Row::Group(_) | Row::Expand => {
                div().h(px(tab.summary.rows[index].sticky_height(compact))).into_any_element()
            }
            Row::File(index) => div()
                .when(tree.page != Page::Working, |row| row.px_3())
                .child(self.file(tree, index, cx))
                .into_any_element(),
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
