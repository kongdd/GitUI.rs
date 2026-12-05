use gitui_rs::git::{Area, ChangeGroup, CommitMode, CommitState, IndexAction};
use gpui::{
    Anchor, Context, Div, FontWeight, Role, SharedString, Stateful, div, prelude::*, px, relative,
    rgb, svg,
};
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    input::Textarea,
    menu::{DropdownMenu, PopupMenuItem},
    tooltip::Tooltip,
};

use super::{
    ChangeSelection, MUTED, PAPER, Page, SELECTED, UNTRACKED, Update, Workspace, Worktree,
    change_stats, column, disclosure, row,
};

pub(super) fn group_height(area: Area, compact: bool) -> f32 {
    if compact && area != Area::Conflicted {
        58.
    } else {
        35.
    }
}

const ACTION_RADIUS: f32 = 1.5;
const UNIFIED_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect x="2" y="3" width="12" height="4" rx="1"/><rect x="2" y="9" width="12" height="4" rx="1"/></svg>"#;
const SPLIT_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect x="2" y="2" width="5" height="12" rx="1"/><rect x="9" y="2" width="5" height="12" rx="1"/></svg>"#;
const COMMIT_OPTIONS: [(CommitMode, &str); 3] = [
    (CommitMode::Amend, "Amend Previous Commit (--amend)"),
    (
        CommitMode::NoVerify,
        "Commit without Commit Hooks (--no-verify)",
    ),
    (
        CommitMode::AmendNoVerify,
        "Amend Commit without Commit Hooks (--amend --no-verify)",
    ),
];

impl Workspace {
    pub(super) fn change_header(
        &self,
        group: &ChangeGroup,
        index: usize,
        compact: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let area = group.area;
        let compact = compact && area != Area::Conflicted;
        let expanded = self.tabs[self.active]
            .tree
            .previews
            .all_expanded_in(&group.indices);
        let stats = change_stats(group.indices.len(), group.lines, "")
            .flex_shrink_0()
            .text_size(px(12.))
            .text_color(rgb(MUTED));
        let modes = (area != Area::Conflicted).then(|| self.diff_modes(area, cx));
        let actions = self
            .change_actions(ChangeSelection::Group(area), cx)
            .map(|actions| actions.block_mouse_except_scroll());
        let top = row()
            .gap_2()
            .child(disclosure(expanded, 0x94999c))
            .children(modes)
            .child(div().flex_1().min_w_0().truncate().child(area.title()));
        column()
            .id(("change-group", index))
            .role(Role::Group)
            .aria_label(area.title())
            .aria_expanded(expanded)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_group_diffs(index, cx)))
            .h(px(group_height(area, compact)))
            .px_1()
            .justify_center()
            .bg(rgb(if area == Area::Untracked {
                UNTRACKED
            } else {
                PAPER
            }))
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

    fn diff_modes(&self, area: Area, cx: &Context<Self>) -> Div {
        let split = self.tabs[self.active].split_diffs.contains(&area);
        row()
            .block_mouse_except_scroll()
            .flex_shrink_0()
            .gap_0p5()
            .children(
                [
                    (false, "Unified diff", UNIFIED_ICON),
                    (true, "Side-by-side diff", SPLIT_ICON),
                ]
                .map(|(layout, label, icon)| {
                    let active = layout == split;
                    Button::new(label)
                        .ghost()
                        .xsmall()
                        .size(px(23.))
                        .p_0()
                        .rounded(px(3.))
                        .when(active, |button| button.bg(rgb(SELECTED)))
                        .accessibility_label(label)
                        .tooltip(label)
                        .child(
                            svg()
                                .data(icon.as_bytes())
                                .size(px(14.))
                                .text_color(rgb(if active { 0x1875b6 } else { MUTED })),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let tab = &mut this.tabs[this.active];
                            let changed = if layout {
                                tab.split_diffs.insert(area)
                            } else {
                                tab.split_diffs.remove(&area)
                            };
                            if changed {
                                tab.summary.remeasure();
                                cx.notify();
                            }
                        }))
                }),
            )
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
        let discard = area
            .can_discard()
            .then(|| self.discard_button(selection, bulk, cx));
        let index = change_button(label, !self.busy, bulk).on_click(cx.listener(
            move |this, _, window, cx| {
                if let Some(tree) = this.tree() {
                    let files = selection.files(&tree.catalog.status.changes);
                    this.update(Update::Index(files), window, cx);
                }
            },
        ));
        Some(
            action_lane()
                .child(div().flex_1().min_w_0().children(discard))
                .child(div().flex_1().min_w_0().child(index)),
        )
    }

    fn discard_button(&self, selection: ChangeSelection, bulk: bool, cx: &Context<Self>) -> Button {
        let armed = self.discard.is_armed(selection);
        let label = match (bulk, armed) {
            (false, false) => "Discard",
            (false, true) => "Discard!",
            (true, false) => "Discard All",
            (true, true) => "Discard All!",
        };
        change_button("discard", !self.busy, bulk)
            .label(label)
            .when(armed, |button| {
                button
                    .danger()
                    .bg(rgb(0xe84f59))
                    .border_color(rgb(0xe84f59))
                    .text_color(rgb(0xffffff))
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        if this.discard.cancel() {
                            cx.notify();
                        }
                    }))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.press_discard(selection, window, cx);
            }))
    }

    pub(super) fn composer(&self, tree: &Worktree, cx: &Context<Self>) -> Div {
        let stats = tree.catalog.pending_stats.total;
        column()
            .flex_shrink_0()
            .px_1()
            .pt_1()
            .pb_2()
            .gap_1()
            .bg(rgb(PAPER))
            .child(
                Textarea::new(&self.tabs[self.active].message)
                    .aria_label("Commit message")
                    .appearance(false)
                    .bordered(false)
                    .small()
                    .w_full()
                    .px_0()
                    .disabled(self.busy),
            )
            .when(stats.files > 0, |composer| {
                composer.child(change_stats(stats.files, stats.lines, " changed:").gap_1())
            })
            .child(self.composer_footer(tree, cx))
    }

    fn composer_footer(&self, tree: &Worktree, cx: &Context<Self>) -> Div {
        row()
            .gap_2()
            .child(author_label(tree.catalog.author.as_deref()))
            .child(self.commit_actions(tree, cx))
    }

    fn commit_actions(&self, tree: &Worktree, cx: &Context<Self>) -> Div {
        let state = tree.catalog.status.commit_state();
        let label: SharedString = match state {
            CommitState::Empty => "Nothing to commit".into(),
            CommitState::Conflicted => "Resolve conflicts".into(),
            CommitState::Ready(1) => "Commit 1 file".into(),
            CommitState::Ready(count) => format!("Commit {count} files").into(),
        };
        let message = self.tabs[self.active].message.read(cx).value();
        let allows =
            |mode: CommitMode| !self.busy && mode.allows(state, tree.catalog.has_head, &message);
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

fn commit_button(id: &'static str, enabled: bool) -> Button {
    action_button(id, enabled)
        .rounded_none()
        .bg(rgb(0xc6cdd1))
        .text_color(rgb(if enabled { 0x404040 } else { 0x50575b }))
}

fn action_button(id: &'static str, enabled: bool) -> Button {
    Button::new(id)
        .secondary()
        .xsmall()
        .h(px(27.))
        .shadow_none()
        .font_weight(FontWeight::NORMAL)
        .disabled(!enabled)
}

fn action_lane() -> Div {
    row()
        .w(relative(0.27))
        .min_w(px(162.))
        .max_w(px(224.))
        .flex_shrink_0()
        .gap_1()
}

fn change_button(label: &'static str, enabled: bool, bulk: bool) -> Button {
    let (fill, border) = if bulk {
        (0xebedef, 0xcdd2d6)
    } else {
        (0xaabfd0, 0xaabfd0)
    };
    action_button(label, enabled)
        .label(label)
        .w_full()
        .rounded(px(if bulk { ACTION_RADIUS } else { 4. }))
        .when(bulk, |button| button.border_1())
        .bg(rgb(fill))
        .border_color(rgb(border))
        .text_color(rgb(0x3d4852))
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
