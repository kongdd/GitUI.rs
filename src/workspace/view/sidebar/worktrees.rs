use gitui_rs::git::{WorktreeAction, WorktreeEntry, WorktreeList};
use gpui::{
    AnyElement, ClipboardItem, Context, Div, FontWeight, Stateful, div, prelude::*, px, rgb,
};
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    menu::{ContextMenuExt, PopupMenuItem},
    tooltip::Tooltip,
};

use super::{
    LOCATION_INDENT, LOCATION_ROW_HEIGHT, Workspace, Worktree, column, location_disclosure,
    location_row,
};

use crate::workspace::linked_worktrees::{SectionAction, worktree_label};

const WORKTREES: &str = "Worktrees";

impl Workspace {
    pub(super) fn worktrees_group(
        &self,
        tree: &Worktree,
        list: &WorktreeList,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let expanded = self.tab().unwrap().open_groups.contains(WORKTREES);
        let toggle = cx.listener(|this, _, _, cx| this.toggle_group(WORKTREES, cx));
        let label = format!("WORKTREES ({})", list.entries.len());
        let header = location_row()
            .id("worktrees-header")
            .font_weight(FontWeight::BOLD)
            .child(location_disclosure(label, expanded, Some(toggle)))
            .child(
                Button::new("add-worktree")
                    .ghost()
                    .with_size(px(LOCATION_ROW_HEIGHT))
                    .label("+")
                    .accessibility_label("Add Worktree")
                    .tooltip("Add Worktree")
                    .disabled(self.busy)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.show_add_worktree(window, cx)),
                    ),
            );
        let header = if self.busy {
            header.into_any_element()
        } else {
            let workspace = cx.weak_entity();
            let actions = SectionAction::available(list);
            header
                .context_menu(move |menu, _, _| {
                    actions.iter().copied().fold(menu, |menu, action| {
                        let workspace = workspace.clone();
                        menu.item(PopupMenuItem::new(action.label()).on_click(
                            move |_, window, cx| {
                                let _ = workspace.update(cx, |this, cx| {
                                    this.worktree_section_action(action, window, cx)
                                });
                            },
                        ))
                    })
                })
                .into_any_element()
        };
        column().id(WORKTREES).child(header).when(expanded, |group| {
            group.children(
                list.entries
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| self.worktree_row(tree, entry, index, cx)),
            )
        })
    }

    fn worktree_row(
        &self,
        tree: &Worktree,
        entry: &WorktreeEntry,
        index: usize,
        cx: &Context<Self>,
    ) -> AnyElement {
        let current = entry.path == tree.repo.root();
        let actions = self.row_actions(entry, current);
        let path = gitui_rs::external_path(&entry.path).display().to_string();
        let label = worktree_label(entry, current);
        let tooltip = format!("{label}\n{path}");
        let mut row = location_row()
            .id(("worktree", index))
            .pl(px(LOCATION_INDENT))
            .when(current, |row| row.font_weight(FontWeight::BOLD))
            .when(!entry.available, |row| row.text_color(rgb(0x7f858a)))
            .child(div().min_w_0().text_ellipsis().child(label.clone()))
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx));
        if actions.contains(&WorktreeAction::Open) {
            let (repo, target) = (tree.repo.clone(), entry.path.clone());
            row = row
                .role(gpui::Role::Button)
                .aria_label(format!("Open Worktree: {label}, {path}"))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.worktree_action(
                        repo.clone(),
                        target.clone(),
                        WorktreeAction::Open,
                        window,
                        cx,
                    );
                }));
        }
        if entry.available && !self.busy {
            let name = gitui_rs::ui::repo_name(&entry.path).into_owned();
            let (workspace, repo, path) = (cx.weak_entity(), tree.repo.clone(), entry.path.clone());
            return row
                .context_menu(move |menu, _, _| {
                    let menu = actions.iter().copied().fold(menu, |menu, action| {
                        let label = match action {
                            WorktreeAction::Open => format!("Open {name}"),
                            WorktreeAction::Lock => format!("Lock {name}"),
                            WorktreeAction::Unlock => format!("Unlock {name}"),
                            WorktreeAction::Remove => format!("Remove {name}…"),
                            WorktreeAction::Move => format!("Move {name}…"),
                        };
                        let (workspace, repo, path) =
                            (workspace.clone(), repo.clone(), path.clone());
                        menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                            let _ = workspace.update(cx, |this, cx| {
                                this.worktree_action(
                                    repo.clone(),
                                    path.clone(),
                                    action,
                                    window,
                                    cx,
                                );
                            });
                        }))
                    });
                    let name = name.clone();
                    menu.item(PopupMenuItem::new(format!("Copy '{name}'")).on_click(
                        move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(name.clone()));
                        },
                    ))
                })
                .into_any_element();
        }
        row.into_any_element()
    }
}
