use gitui_rs::git::Area;
use gpui::{
    AnyElement, AvailableSpace, Canvas, Context, Div, ListAlignment, ListState, Stateful, canvas,
    div, list, point, prelude::*, px,
};

use super::{EXPAND_CONTROL_HEIGHT, Page, Workspace, Worktree, column, commit_header, section};

pub(in crate::workspace) struct Summary {
    rows: Vec<Row>,
    file_rows: Vec<usize>,
    expand_row: Option<usize>,
    state: ListState,
}

enum Row {
    Commit(usize),
    Group(&'static str, usize),
    Expand,
    File(usize),
}

impl Summary {
    pub(in crate::workspace) fn new(tree: &Worktree) -> Self {
        let mut rows = Vec::new();
        if let Page::Commit(index) = tree.page {
            rows.push(Row::Commit(index));
        }
        let mut file_rows = vec![0; tree.file_count()];
        let mut expand_row = None;
        let mut append = |title, files: Vec<usize>| {
            if !files.is_empty() {
                rows.push(Row::Group(title, files.len()));
                if expand_row.is_none() {
                    expand_row = Some(rows.len());
                    rows.push(Row::Expand);
                }
                for index in files {
                    file_rows[index] = rows.len();
                    rows.push(Row::File(index));
                }
            }
        };
        match tree.page {
            Page::Working => {
                for area in Area::ALL {
                    let files = tree
                        .catalog
                        .status
                        .changes
                        .iter()
                        .enumerate()
                        .filter_map(|(i, change)| (change.area == area).then_some(i));
                    append(area.title(), files.collect());
                }
            }
            Page::Commit(_) => append("Changed Files", (0..tree.file_count()).collect()),
        }
        let state = ListState::new(rows.len(), ListAlignment::Top, px(100.));
        Self {
            rows,
            file_rows,
            expand_row,
            state,
        }
    }

    pub(in crate::workspace) fn remeasure(&self) {
        self.state.remeasure();
    }

    pub(in crate::workspace) fn remeasure_file(&self, index: usize) {
        let row = self.file_rows[index];
        self.state.remeasure_items(row..row + 1);
    }
}

impl Workspace {
    pub(super) fn summary(&self, cx: &Context<Self>) -> Div {
        let tab = &self.tabs[self.active];
        let state = tab.summary.state.clone();
        let workspace = cx.weak_entity();
        let files = list(state.clone(), move |index, _, cx| {
            workspace
                .update(cx, |this, cx| this.summary_row(index, cx))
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
            .children(
                tab.summary
                    .expand_row
                    .map(|row| sticky_row(state, row, self.expand_control(&tab.tree, cx))),
            )
    }

    fn summary_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let tab = &self.tabs[self.active];
        let tree = &tab.tree;
        match tab.summary.rows[index] {
            Row::Commit(index) => {
                commit_header(&tree.catalog.commits[index], tree).into_any_element()
            }
            Row::Group(title, count) => section(title, count).into_any_element(),
            Row::Expand => div().h(px(EXPAND_CONTROL_HEIGHT)).into_any_element(),
            Row::File(index) => div()
                .px_3()
                .child(self.file(tree, index, cx))
                .into_any_element(),
        }
    }
}

fn sticky_row(state: ListState, row: usize, control: Stateful<Div>) -> Canvas<Option<AnyElement>> {
    // Prepaint after the list so the row and overlay use the same scroll position.
    canvas(
        move |bounds, window, cx| {
            let y = if row < state.logical_scroll_top().item_ix {
                bounds.top()
            } else {
                state.bounds_for_item(row)?.top().max(bounds.top())
            };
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
