use gitui_rs::git::history::{BranchAction, CommitAction, HistoryBranch, ResetMode};
use gpui::{Context, WeakEntity, Window};
use gpui_component::menu::{PopupMenu, PopupMenuItem};

use super::Workspace;
use crate::workspace::history::{HistoryRequest, HistoryTarget};

#[derive(Clone)]
pub(super) struct HistoryMenu {
    pub workspace: WeakEntity<Workspace>,
    pub target: HistoryTarget,
}

impl HistoryMenu {
    pub fn build(
        &self,
        mut menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let branches = self.target.branches();
        let multiple_local = branches.iter().filter(|branch| !branch.remote).count() > 1;
        for branch in &branches {
            menu = self.branch_section(menu, branch, multiple_local).separator();
        }
        let short = &self.target.commit().id()[..8];
        for (action, label) in [
            (CommitAction::Checkout, "Checkout Commit".into()),
            (CommitAction::Revert, format!("Revert {short}")),
            (CommitAction::CherryPick, format!("Cherry Pick {short}")),
            (CommitAction::Copy, format!("Copy '{short}…'")),
        ] {
            if self.shows(action) {
                let enabled =
                    action.enabled(self.target.commit().id(), self.target.catalog.head.as_deref());
                menu =
                    menu.item(self.item(label, HistoryRequest::Commit(action)).disabled(!enabled));
            }
        }
        menu = self.commit_submenus(menu.separator(), window, cx);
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
            if !branch.shows(action, catalog.has_remote_branches) {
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
            menu = menu.item(
                self.item(label, HistoryRequest::Branch(action, branch.clone())).disabled(!enabled),
            );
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
        if self.shows(CommitAction::EditMessage) {
            let this = self.clone();
            menu = menu.submenu("Edit", window, cx, move |menu, _, _| {
                menu.item(this.item(
                    "Edit Commit Message…",
                    HistoryRequest::Commit(CommitAction::EditMessage),
                ))
            });
        }
        if let Some(branch) = self.target.catalog.status.local_branch() {
            let this = self.clone();
            menu = menu.submenu(
                format!("Reset {branch} to This Commit"),
                window,
                cx,
                move |mut menu, _, _| {
                    for mode in ResetMode::ALL {
                        let label = match mode {
                            ResetMode::Soft => "Soft – Keep index and working tree",
                            ResetMode::Mixed => "Mixed (Default) – Keep working tree",
                            ResetMode::Keep => "Keep – Abort if local changes would be lost",
                            ResetMode::Hard => "Hard – Discard local changes",
                        };
                        menu = menu.item(
                            this.item(label, HistoryRequest::Commit(CommitAction::Reset(mode))),
                        );
                    }
                    menu
                },
            );
        }
        menu
    }

    fn item(&self, label: impl Into<gpui::SharedString>, request: HistoryRequest) -> PopupMenuItem {
        let this = self.clone();
        PopupMenuItem::new(label).on_click(move |_, window, cx| {
            let (this, request) = (this.clone(), request.clone());
            window.defer(cx, move |window, cx| {
                let _ = this.workspace.update(cx, |workspace, cx| {
                    workspace.history_request(this.target, request, window, cx)
                });
            });
        })
    }
}
