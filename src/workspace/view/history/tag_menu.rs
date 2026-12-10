use gitui_rs::git::{Reference, history::TagAction};
use gpui::{AnyElement, Context, Div, Stateful, WeakEntity, prelude::*, px};
use gpui_component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};

use super::{Workspace, Worktree, menu::HistoryMenu};
use crate::workspace::history::{HistoryTarget, TagTarget};

pub(in crate::workspace::view) fn tag_context_menu(
    row: Stateful<Div>,
    tree: &Worktree,
    tag: &Reference,
    can_sync: bool,
    cx: &Context<Workspace>,
) -> AnyElement {
    let workspace = cx.weak_entity();
    let tags = TagMenu::new(
        workspace.clone(),
        TagTarget { repo: tree.repo.clone(), tag: tag.clone() },
        tree.catalog.sync.remotes(),
        can_sync,
    );
    let catalog = &tree.catalog;
    let commit =
        catalog.commits.iter().position(|commit| tag.points_to(commit)).map(|index| HistoryMenu {
            workspace: workspace.clone(),
            selected: vec![index],
            target: HistoryTarget { repo: tree.repo.clone(), catalog: catalog.clone(), index },
        });
    row.context_menu(move |menu, window, cx| {
        let menu = tags.build(menu);
        match &commit {
            Some(commit) => commit.build(menu.separator(), window, cx),
            None => menu,
        }
    })
    .into_any_element()
}

pub(super) struct TagMenu {
    workspace: WeakEntity<Workspace>,
    target: TagTarget,
    actions: Vec<TagAction>,
    multiple_remotes: bool,
}

impl TagMenu {
    pub fn new(
        workspace: WeakEntity<Workspace>,
        target: TagTarget,
        remotes: &[String],
        can_sync: bool,
    ) -> Self {
        let remotes = if can_sync { remotes } else { &[] };
        let actions = TagAction::menu(target.repo.is_local(), remotes);
        Self { workspace, target, actions, multiple_remotes: remotes.len() > 1 }
    }

    pub fn build(&self, menu: PopupMenu) -> PopupMenu {
        let mut menu = menu.min_w(px(210.));
        let mut separated = false;
        for action in &self.actions {
            if !separated && matches!(action, TagAction::DeleteRemote(_)) {
                menu = menu.separator();
                separated = true;
            }
            menu = menu.item(item(&self.workspace, &self.target, action, self.multiple_remotes));
        }
        menu
    }
}

fn item(
    workspace: &WeakEntity<Workspace>,
    target: &TagTarget,
    action: &TagAction,
    multiple_remotes: bool,
) -> PopupMenuItem {
    let name = &target.tag.name;
    let label = match action {
        TagAction::CreateBranch => format!("Create Branch from Tag {name}…"),
        TagAction::Checkout => format!("Checkout Tag {name}"),
        TagAction::Delete => format!("Delete Tag {name}"),
        TagAction::Push(remote) if multiple_remotes => format!("Push Tag {name} to {remote}"),
        TagAction::Push(_) => format!("Push Tag {name}"),
        TagAction::Copy => format!("Copy '{name}'"),
        TagAction::DeleteRemote(remote) => format!("Delete Tag {name} from {remote}"),
    };
    let (workspace, target, action) = (workspace.clone(), target.clone(), action.clone());
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        let (workspace, target, action) = (workspace.clone(), target.clone(), action.clone());
        window.defer(cx, move |window, cx| {
            let _ = workspace.update(cx, |this, cx| this.tag_request(target, action, window, cx));
        });
    })
}
