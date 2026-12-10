use gitui_rs::git::{
    Reference,
    history::{BranchAction, CommitAction, HistoryBranch, HistoryEdit, ResetMode, history_edits},
};
use gpui::{Context, FontWeight, SharedString, WeakEntity, Window, div, prelude::*, px};
use gpui_component::{
    menu::{PopupMenu, PopupMenuItem},
    v_flex,
};

use super::{Workspace, tag_menu::TagMenu};
use crate::workspace::history::{HistoryRequest, HistoryTarget, TagTarget};

#[derive(Clone)]
pub(super) struct HistoryMenu {
    pub workspace: WeakEntity<Workspace>,
    pub target: HistoryTarget,
    pub selected: Vec<usize>,
}

impl HistoryMenu {
    pub fn build_with_tags(
        &self,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
        can_sync: bool,
    ) -> PopupMenu {
        let menu = if self.selected.len() == 1 {
            self.tag_section(menu, window, cx, can_sync)
        } else {
            menu
        };
        self.build(menu, window, cx)
    }

    pub fn build(
        &self,
        mut menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        menu = menu.min_w(px(196.));
        if self.selected.len() > 1 {
            return if self.target.repo.is_local() {
                self.edit_submenu(menu, window, cx)
            } else {
                menu
            };
        }
        let branches = self.target.branches();
        let multiple_local = branches.iter().filter(|branch| !branch.remote).count() > 1;
        for branch in &branches {
            menu = self.branch_section(menu, branch, multiple_local).separator();
        }
        for (action, label) in [
            (CommitAction::Checkout, "Checkout Commit"),
            (CommitAction::Revert, "Revert Commit"),
            (CommitAction::CherryPick, "Cherry-Pick Commit"),
            (CommitAction::Copy, "Copy Commit Hash"),
        ] {
            let request = HistoryRequest::Commit(action);
            if request.allowed(self.target.repo.is_local()) && self.shows(action) {
                let enabled =
                    action.enabled(self.target.commit().id(), self.target.catalog.head.as_deref());
                menu = menu.item(self.item(label, request).disabled(!enabled));
            }
        }
        if self.target.repo.is_local() {
            menu = self.commit_submenus(menu.separator(), window, cx);
        }
        let hidden = self.target.catalog.filter.has_hidden();
        if !branches.is_empty() || hidden {
            menu = menu.separator();
        }
        if !branches.is_empty() {
            menu =
                menu.item(self.item("Hide All Branches on Commit", HistoryRequest::HideBranches));
        }
        if hidden {
            menu = menu.item(self.item("Show All Hidden Branches", HistoryRequest::ShowBranches));
        }
        menu
    }

    fn tag_section(
        &self,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
        can_sync: bool,
    ) -> PopupMenu {
        let catalog = &self.target.catalog;
        let tags: Vec<_> = catalog
            .commit_refs(self.target.index)
            .filter_map(|(group, tag)| group.is_tags().then_some(tag))
            .collect();
        let tag_menu = |tag: &Reference| {
            TagMenu::new(
                self.workspace.clone(),
                TagTarget { repo: self.target.repo.clone(), tag: tag.clone() },
                catalog.sync.remotes(),
                can_sync,
            )
        };
        let menu = match tags.as_slice() {
            [] => return menu,
            [tag] => tag_menu(tag).build(menu),
            _ => tags.into_iter().fold(menu, |menu, tag| {
                let actions = tag_menu(tag);
                menu.submenu(format!("Tag {}", tag.name), window, cx, move |menu, _, _| {
                    actions.build(menu)
                })
            }),
        };
        menu.separator()
    }

    fn shows(&self, action: CommitAction) -> bool {
        let catalog = &self.target.catalog;
        action.shows(Some(self.target.commit()), catalog.head.as_deref(), &catalog.status)
    }

    fn branch_section(
        &self,
        mut menu: PopupMenu,
        branch: &HistoryBranch,
        multiple_local: bool,
    ) -> PopupMenu {
        let catalog = &self.target.catalog;
        let name = &branch.name;
        for action in BranchAction::ALL {
            let request = HistoryRequest::Branch(action, branch.clone());
            if !request.allowed(self.target.repo.is_local())
                || !branch.shows(action, catalog.has_remote_branches)
            {
                continue;
            }
            let label = match action {
                BranchAction::Checkout => format!("Checkout {name}"),
                BranchAction::Delete => format!("Delete {name}"),
                BranchAction::Rename => format!("Rename {name}…"),
                BranchAction::Copy => format!("Copy '{name}'"),
                BranchAction::SetUpstream if multiple_local => format!("Set Upstream for {name}…"),
                BranchAction::UnsetUpstream if multiple_local => {
                    format!("Unset Upstream for {name}")
                }
                BranchAction::Search if multiple_local => format!("Search {name}…"),
                BranchAction::SetUpstream => "Set Upstream…".into(),
                BranchAction::UnsetUpstream => "Unset Upstream".into(),
                BranchAction::Search => "Search…".into(),
            };
            let enabled = branch.enabled(action, catalog.status.local_branch());
            menu = menu.item(self.item(label, request).disabled(!enabled));
        }
        menu
    }

    fn commit_submenus(
        &self,
        mut menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let this = self.clone();
        menu = menu.submenu("Create", window, cx, move |menu, _, _| {
            menu.item(this.item("Branch…", HistoryRequest::Commit(CommitAction::CreateBranch)))
                .item(this.item("Tag…", HistoryRequest::Commit(CommitAction::CreateTag)))
        });
        menu = self.edit_submenu(menu, window, cx);
        if let Some(branch) = self.target.catalog.status.local_branch() {
            let this = self.clone();
            menu = menu.submenu(
                format!("Reset {branch} to This Commit"),
                window,
                cx,
                move |menu, _, _| {
                    ResetMode::ALL.into_iter().fold(menu.min_w(px(208.)), |menu, mode| {
                        let menu = if mode == ResetMode::Hard { menu.separator() } else { menu };
                        menu.item(this.with_request(
                            reset_item(mode),
                            HistoryRequest::Commit(CommitAction::Reset(mode)),
                        ))
                    })
                },
            );
        }
        menu
    }

    fn edit_submenu(
        &self,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let catalog = &self.target.catalog;
        let actions = history_edits(
            &catalog.commits,
            catalog.head.as_deref(),
            &catalog.ancestors,
            &catalog.status,
            catalog.operation,
            &self.selected,
        );
        if actions.is_empty() {
            return menu;
        }
        let this = self.clone();
        let dirty = catalog.status_pending || catalog.status.has_changes();
        menu.submenu("Edit", window, cx, move |menu, _, _| {
            let blocker = actions.iter().find_map(|plan| plan.worktree_blocker(dirty));
            let menu = match blocker {
                Some(reason) => menu.label(reason).separator(),
                None => menu,
            };
            let mut last_group = None;
            actions.iter().fold(menu, |menu, plan| {
                let action = plan.action();
                let group = match action {
                    HistoryEdit::Message | HistoryEdit::Contents => 0,
                    HistoryEdit::SquashParent | HistoryEdit::Squash | HistoryEdit::Fixup => 1,
                    HistoryEdit::MoveUp | HistoryEdit::MoveDown => 2,
                    HistoryEdit::Drop => 3,
                };
                let menu = if last_group.replace(group).is_some_and(|last| last != group) {
                    menu.separator()
                } else {
                    menu
                };
                let item = this.item(action.label(), HistoryRequest::Edit(plan.clone()));
                menu.item(item.disabled(plan.worktree_blocker(dirty).is_some()))
            })
        })
    }

    fn item(&self, label: impl Into<SharedString>, request: HistoryRequest) -> PopupMenuItem {
        self.with_request(PopupMenuItem::new(label), request)
    }

    fn with_request(&self, item: PopupMenuItem, request: HistoryRequest) -> PopupMenuItem {
        let (workspace, target) = (self.workspace.clone(), self.target.clone());
        item.on_click(move |_, window, cx| {
            let (target, request, workspace) = (target.clone(), request.clone(), workspace.clone());
            window.defer(cx, move |window, cx| {
                let _ = workspace
                    .update(cx, |this, cx| this.history_request(target, request, window, cx));
            });
        })
    }
}

fn reset_item(mode: ResetMode) -> PopupMenuItem {
    let (title, detail) = match mode {
        ResetMode::Soft => ("Soft", "Keep index and working tree"),
        ResetMode::Mixed => ("Mixed (Default)", "Unstage changes; keep working tree"),
        ResetMode::Keep => ("Keep", "Abort if local changes would be lost"),
        ResetMode::Hard => ("Hard", "Discard local changes"),
    };
    PopupMenuItem::element(move |_, _| {
        v_flex()
            .py(px(3.))
            .line_height(px(16.))
            .child(div().font_weight(FontWeight::MEDIUM).child(title))
            .child(div().text_size(px(11.)).opacity(0.85).child(detail))
    })
    .accessibility_label(format!("{title} — {detail}"))
}
