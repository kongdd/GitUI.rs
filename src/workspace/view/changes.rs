use gitui_rs::git::{
    Area, ChangeGroup, CommitMode, CommitState, IndexAction, RemovalAction,
    history::HistoryOperation,
};
use gpui::{
    Anchor, Context, Div, FontWeight, Pixels, Role, SharedString, Stateful, div, prelude::*, px,
    relative, rgb,
};
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    input::Textarea,
    menu::{DropdownMenu, PopupMenuItem},
    tooltip::Tooltip,
};

use super::{
    BORDER, ChangeSelection, HISTORY_ROW_HEIGHT, MUTED, PANE_TOP_INSET, PAPER, Page, Workspace,
    Worktree, change_stats, chip, column, disclosure, line_count_chips, row,
};

pub(super) fn compact_group(area: Area, compact: bool) -> bool {
    compact && area != Area::Conflicted
}

pub(super) fn group_height(compact: bool) -> f32 {
    if compact { 58. } else { 35. }
}

const ACTION_RADIUS: f32 = 1.5;
const COMMIT_OPTIONS: [(CommitMode, &str); 3] = [
    (CommitMode::Amend, "Amend Previous Commit (--amend)"),
    (CommitMode::NoVerify, "Commit without Commit Hooks (--no-verify)"),
    (CommitMode::AmendNoVerify, "Amend Commit without Commit Hooks (--amend --no-verify)"),
];

impl Workspace {
    pub(super) fn change_header(
        &self,
        group: &ChangeGroup,
        index: usize,
        compact: bool,
        line_count_width: Option<Pixels>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let area = group.area;
        let tree = self.tree().unwrap();
        let expanded = tree.previews.all_expanded_in(&group.indices);
        let lines = self.settings.group_lines(&tree.catalog.status, group);
        let stats = group_stats(group, lines, line_count_width);
        let actions = self
            .change_actions(ChangeSelection::Group(area), cx)
            .map(|actions| actions.block_mouse_except_scroll());
        group_header(index, area.title(), expanded, compact_group(area, compact), stats, actions)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_group_diffs(index, cx)))
    }

    pub(super) fn changed_files_header(
        &self,
        tree: &Worktree,
        index: usize,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let count = tree.file_count();
        group_header(
            index,
            "Changed Files",
            tree.previews.all_expanded(count),
            false,
            chip(count.to_string()),
            None,
        )
        .on_click(cx.listener(|this, _, _, cx| this.toggle_all_files(cx)))
    }

    pub(super) fn change_actions(
        &self,
        selection: ChangeSelection,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let tree = self.tree().filter(|tree| tree.page == Page::Working)?;
        let area = selection.area(&tree.catalog.status.changes)?;
        let bulk = matches!(selection, ChangeSelection::Group(_));
        let label = match (area.index_action()?, bulk) {
            (IndexAction::Stage, false) => "Stage",
            (IndexAction::Stage, true) => "Stage All",
            (IndexAction::Unstage, false) => "Unstage",
            (IndexAction::Unstage, true) => "Unstage All",
        };
        let removal =
            area.removal_action().map(|action| self.removal_button(action, selection, bulk, cx));
        let index = change_button(label, !self.busy, bulk, false, cx).on_click(cx.listener(
            move |this, _, window, cx| {
                if let Some(tree) = this.tree() {
                    let files = selection.files(&tree.catalog.status.changes);
                    this.change_index(files, window, cx);
                }
            },
        ));
        Some(
            action_lane()
                .child(div().flex_1().min_w_0().children(removal))
                .child(div().flex_1().min_w_0().child(index)),
        )
    }

    fn removal_button(
        &self,
        action: RemovalAction,
        selection: ChangeSelection,
        bulk: bool,
        cx: &Context<Self>,
    ) -> Button {
        let armed = self.removal.is_armed(selection);
        let label = match (action, bulk) {
            (RemovalAction::Discard, false) => ["Discard", "Discard!"],
            (RemovalAction::Discard, true) => ["Discard All", "Discard All!"],
            (RemovalAction::Delete, false) => ["Delete", "Delete!"],
            (RemovalAction::Delete, true) => ["Delete All", "Delete All!"],
        }[usize::from(armed)];
        change_button("remove-change", !self.busy, bulk, armed, cx)
            .label(label)
            .when(armed, |button| {
                button.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if this.removal.cancel() {
                        cx.notify();
                    }
                }))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.press_removal(selection, window, cx);
            }))
    }

    pub(super) fn composer(&self, tree: &Worktree, cx: &Context<Self>) -> Div {
        if tree.catalog.operation == Some(HistoryOperation::Rebase) {
            return self.rebase_actions(cx);
        }
        let stats = tree.catalog.pending_stats.total;
        let lines = self
            .settings
            .total_lines(tree.catalog.status.changes.iter().map(|change| &change.file));
        let tab = self.tab().unwrap();
        let undo = tab.can_restore_message(cx);
        column()
            .flex_shrink_0()
            .px_1()
            .pt(PANE_TOP_INSET)
            .pb_2()
            .gap_1()
            .bg(rgb(PAPER))
            .child(
                row()
                    .gap_1()
                    .pr_1()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .rounded(px(3.))
                    .child(
                        Textarea::new(&tab.message)
                            .aria_label("Commit message")
                            .appearance(false)
                            .bordered(false)
                            .small()
                            .text_size(px(13.))
                            .flex_1()
                            .min_w_0()
                            .min_h(HISTORY_ROW_HEIGHT)
                            .px_0()
                            .disabled(self.busy),
                    )
                    .child(self.ai_button(cx)),
            )
            .when(stats.files > 0 || undo, |composer| {
                let stats = row().justify_between().when(stats.files > 0, |row| {
                    row.child(change_stats(stats.files, lines, " changed:").gap_1())
                });
                composer.child(stats.when(undo, |row| row.child(self.undo_ai_button(cx))))
            })
            .child(self.composer_footer(tree, cx))
            .when_some(tab.ai_error.clone(), |composer, error| {
                composer.child(self.ai_failure(error, tab.ai_retry, cx))
            })
    }

    fn rebase_actions(&self, cx: &Context<Self>) -> Div {
        let actions = [(false, "Continue Rebase"), (true, "Abort Rebase")].map(|(abort, label)| {
            action_button(label, !self.busy).label(label).on_click(
                cx.listener(move |this, _, window, cx| this.rebase_control(abort, window, cx)),
            )
        });
        column()
            .flex_shrink_0()
            .p_2()
            .gap_1()
            .bg(rgb(PAPER))
            .child("Rebase in progress. Stage your edits or conflict resolutions, then continue.")
            .child(row().gap_1().children(actions))
    }

    fn composer_footer(&self, tree: &Worktree, cx: &Context<Self>) -> Div {
        row()
            .gap_2()
            .child(author_label(tree.catalog.author.as_deref()))
            .child(self.commit_actions(tree, cx))
    }

    fn commit_actions(&self, tree: &Worktree, cx: &Context<Self>) -> Div {
        let label: SharedString = match tree.catalog.status.commit_state() {
            _ if tree.catalog.status_pending => "Checking working tree…".into(),
            CommitState::Empty => "Nothing to commit".into(),
            CommitState::Conflicted => "Resolve conflicts".into(),
            CommitState::Ready(1) => "Commit 1 file".into(),
            CommitState::Ready(count) => format!("Commit {count} files").into(),
        };
        let message = self.tab().unwrap().message.read(cx).value();
        let allows = |mode| !self.busy && tree.catalog.allows_commit(mode, &message);
        action_lane()
            .gap_0()
            .child(
                commit_button("commit", allows(CommitMode::Normal))
                    .label(label)
                    .flex_1()
                    .min_w_0()
                    .px_2()
                    .rounded_tl(px(ACTION_RADIUS))
                    .rounded_bl(px(ACTION_RADIUS))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.commit(CommitMode::Normal, window, cx);
                    })),
            )
            .child(commit_menu(allows, cx))
    }
}

fn commit_menu(allows: impl Fn(CommitMode) -> bool, cx: &Context<Workspace>) -> impl IntoElement {
    let options = COMMIT_OPTIONS.map(|(mode, label)| (mode, label, allows(mode)));
    let workspace = cx.weak_entity();
    commit_button("commit-options", true)
        .accessibility_label("Commit options")
        .px_0()
        .w(px(19.))
        .rounded_tr(px(ACTION_RADIUS))
        .rounded_br(px(ACTION_RADIUS))
        .border_l_1()
        .border_color(rgb(0xd4dadd))
        .child(disclosure(true, 0x4d5153).size(px(7.5)))
        .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
            for (mode, label, enabled) in options {
                let workspace = workspace.clone();
                menu = menu.item(PopupMenuItem::new(label).disabled(!enabled).on_click(
                    move |_, window, cx| {
                        let _ = workspace.update(cx, |this, cx| this.commit(mode, window, cx));
                    },
                ));
            }
            menu
        })
}

fn group_header(
    index: usize,
    title: &'static str,
    expanded: bool,
    compact: bool,
    stats: Div,
    actions: Option<Div>,
) -> Stateful<Div> {
    let top = row().gap_2().child(disclosure(expanded, 0x94999c)).child(
        div()
            .flex_1()
            .min_w_0()
            .text_size(px(12.))
            .font_weight(FontWeight::BOLD)
            .truncate()
            .child(title),
    );
    column()
        .id(("change-group", index))
        .role(Role::Group)
        .aria_label(title)
        .aria_expanded(expanded)
        .cursor_pointer()
        .h(px(group_height(compact)))
        .px_1()
        .justify_center()
        .bg(rgb(PAPER))
        .block_mouse_except_scroll()
        .child(if compact {
            column()
                .gap_1()
                .child(top.h(px(23.)))
                .child(row().justify_end().gap_2().child(stats).children(actions))
        } else {
            top.h_full().child(stats).children(actions)
        })
}

fn group_stats(
    group: &ChangeGroup,
    lines: Option<gitui_rs::git::LineStats>,
    line_count_width: Option<Pixels>,
) -> Div {
    let files = group.indices.len();
    let unit = if files == 1 { "file" } else { "files" };
    let (removed, added) = lines.map(line_count_chips).unzip();
    row()
        .flex_shrink_0()
        .gap_2()
        .text_size(px(12.))
        .text_color(rgb(MUTED))
        .whitespace_nowrap()
        .child(format!("{files} {unit}"))
        .when_some(line_count_width, |stats, width| {
            let slot = |chip: Option<Div>| div().w(width).children(chip.map(|chip| chip.w_full()));
            stats.child(row().gap_1().child(slot(removed)).child(slot(added)))
        })
}

fn commit_button(id: &'static str, enabled: bool) -> Button {
    action_button(id, enabled).rounded_none().bg(rgb(0xc6cdd1)).text_color(rgb(if enabled {
        0x404040
    } else {
        0x50575b
    }))
}

pub(super) fn action_button(id: &'static str, enabled: bool) -> Button {
    Button::new(id)
        .secondary()
        .xsmall()
        .h(px(27.))
        .shadow_none()
        .font_weight(FontWeight::NORMAL)
        .disabled(!enabled)
}

fn action_lane() -> Div {
    row().w(relative(0.27)).min_w(px(162.)).max_w(px(224.)).flex_shrink_0().gap_1()
}

fn change_button(
    label: &'static str,
    enabled: bool,
    bulk: bool,
    armed: bool,
    cx: &Context<Workspace>,
) -> Button {
    let (fill, border, text) = match (armed, bulk) {
        (true, _) => (0xe84f59, 0xe84f59, 0xffffff),
        (false, true) => (0xebedef, 0xcdd2d6, 0x3d4852),
        (false, false) => (0xaabfd0, 0xaabfd0, 0x3d4852),
    };
    let [fill, border, text] = [fill, border, text].map(|color| gpui::Hsla::from(rgb(color)));
    let hover = gpui::Hsla { s: fill.s * 0.8, l: fill.l * 0.95, ..fill };
    let style =
        ButtonCustomVariant::new(cx).color(border).foreground(text).hover(hover).active(fill);
    action_button(label, enabled)
        .custom(style)
        .label(label)
        .w_full()
        .rounded(px(if bulk { ACTION_RADIUS } else { 4. }))
        .when(bulk, |button| button.border_1())
        .bg(fill)
        .border_color(border)
        .text_color(text)
}

fn author_label(author: Option<&str>) -> Stateful<Div> {
    let author = SharedString::from(author.unwrap_or("Git author unavailable").to_owned());
    div()
        .id("commit-author")
        .flex_1()
        .min_w_0()
        .text_ellipsis()
        .text_color(rgb(MUTED))
        .child(author.clone())
        .tooltip(move |window, cx| Tooltip::new(author.clone()).build(window, cx))
}
