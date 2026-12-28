use gitui_rs::git::{
    RefGroup, Reference,
    history::{BranchAction, HistoryBranch, RefScope},
};
use gpui::{AnyElement, Context, Div, Stateful, WeakEntity, prelude::*, px};
use gpui_component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};

use super::{Workspace, Worktree, defer_menu_action};
use crate::workspace::history::BranchTarget;

pub(in crate::workspace::view) fn branch_context_menu(
    row: Stateful<Div>,
    tree: &Worktree,
    group: &RefGroup,
    reference: &Reference,
    cx: &Context<Workspace>,
) -> AnyElement {
    let Some(branch) = group.branch(reference) else {
        return row.into_any_element();
    };
    let menu = BranchMenu {
        workspace: cx.weak_entity(),
        target: BranchTarget { repo: tree.repo.clone(), catalog: tree.catalog.clone(), branch },
        hidden: tree.catalog.filter.is_hidden(group, reference),
    };
    row.context_menu(move |popup, _, _| menu.build(popup)).into_any_element()
}

struct BranchMenu {
    workspace: WeakEntity<Workspace>,
    target: BranchTarget,
    hidden: bool,
}

impl BranchMenu {
    fn build(&self, mut menu: PopupMenu) -> PopupMenu {
        menu = menu.min_w(px(224.));
        let branch = &self.target.branch;
        for action in BranchAction::MENU {
            if !branch.shows(action, true) {
                continue;
            }
            let item = with_branch_request(
                PopupMenuItem::new(branch_label(action, branch, false)),
                self.workspace.clone(),
                self.target.clone(),
                action,
            );
            menu = menu.item(item);
        }
        let name = branch.name.clone();
        let visibility = if self.hidden { format!("Show {name}") } else { format!("Hide {name}") };
        menu.separator()
            .item(visibility_item(visibility, self.workspace.clone(), branch.name.clone()))
            .item(hide_others_item(self.workspace.clone(), self.target.clone()))
    }
}

pub(super) fn with_branch_request(
    item: PopupMenuItem,
    workspace: WeakEntity<Workspace>,
    target: BranchTarget,
    action: BranchAction,
) -> PopupMenuItem {
    defer_menu_action(item, workspace, move |this, window, cx| {
        this.branch_request(target.clone(), action, window, cx);
    })
}

pub(super) fn branch_label(
    action: BranchAction,
    branch: &HistoryBranch,
    multiple_local: bool,
) -> String {
    let name = &branch.name;
    match action {
        BranchAction::Checkout if branch.remote => format!("Checkout {name} (Detached HEAD)"),
        BranchAction::Checkout => format!("Checkout {name}"),
        BranchAction::CreateLocal => format!("Create Local Branch from {name}…"),
        BranchAction::Delete if branch.remote => format!("Delete Remote Branch {name}"),
        BranchAction::Delete | BranchAction::ForceDelete => format!("Delete Branch {name}"),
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
    }
}

fn visibility_item(label: String, workspace: WeakEntity<Workspace>, name: String) -> PopupMenuItem {
    defer_menu_action(PopupMenuItem::new(label), workspace, move |this, window, cx| {
        this.toggle_location("Remotes", &RefScope::Branch(name.clone()), window, cx);
    })
}

fn hide_others_item(workspace: WeakEntity<Workspace>, target: BranchTarget) -> PopupMenuItem {
    let label = format!("Hide All Branches Except {}", target.branch.name);
    defer_menu_action(PopupMenuItem::new(label), workspace, move |this, window, cx| {
        this.hide_other_branches(&target.branch, window, cx);
    })
}
