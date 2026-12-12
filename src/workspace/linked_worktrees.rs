use std::{path::PathBuf, sync::Arc};

use anyhow::Result;
use gitui_rs::git::{Repository, WorktreeAction, WorktreeEntry, WorktreeList};
use gpui::{Context, Window};

use super::Workspace;

mod dialog;
mod maintenance;
pub(super) use maintenance::SectionAction;

pub(super) fn worktree_label(entry: &WorktreeEntry, current: bool) -> String {
    let mut label = gitui_rs::ui::repo_name(&entry.path).into_owned();
    for (show, status) in
        [(current, "Current"), (entry.locked, "Locked"), (!entry.available, "Unavailable")]
    {
        if show {
            label.push_str(" · ");
            label.push_str(status);
        }
    }
    let head = match (&entry.branch, &entry.head) {
        (Some(branch), _) => branch.clone(),
        _ if entry.bare => "Bare repository".into(),
        (_, Some(id)) => format!("Detached HEAD ({})", id.get(..7).unwrap_or(id)),
        _ => "Detached HEAD".into(),
    };
    format!("{label} · {head}")
}

pub(super) fn action_label(action: WorktreeAction) -> &'static str {
    match action {
        WorktreeAction::Open => "Open Worktree",
        WorktreeAction::Lock => "Lock Worktree",
        WorktreeAction::Unlock => "Unlock Worktree",
        WorktreeAction::Remove => "Remove Worktree",
        WorktreeAction::Move => "Move Worktree",
    }
}

impl Workspace {
    pub(super) fn worktree_action(
        &mut self,
        repo: Repository,
        path: PathBuf,
        action: WorktreeAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_manage_worktrees(&repo) {
            return;
        }
        if action == WorktreeAction::Move {
            self.choose_worktree_destination(repo, path, window, cx);
        } else if action == WorktreeAction::Remove {
            let detail = format!(
                "{}\n\nRemoval is blocked by local changes, untracked files, or ignored files. Any GitUI commit draft for this worktree will be discarded.",
                gitui_rs::external_path(&path).display()
            );
            Self::confirm(
                "Remove Worktree?",
                &detail,
                "Remove",
                window,
                cx,
                move |this, window, cx| {
                    this.apply_worktree_action(repo, path, action, window, cx);
                },
            );
        } else {
            self.apply_worktree_action(repo, path, action, window, cx);
        }
    }

    fn apply_worktree_action(
        &mut self,
        repo: Repository,
        path: PathBuf,
        action: WorktreeAction,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_manage_worktrees(&repo) {
            return;
        }
        self.run_command(
            action_label(action),
            window,
            cx,
            move || {
                repo.act_on_worktree(&path, action)?;
                let refreshed = (action != WorktreeAction::Open).then(|| repo.worktrees());
                Ok((path, refreshed))
            },
            move |this, (path, refreshed), window, cx| {
                if let Some(list) = refreshed {
                    if action == WorktreeAction::Remove
                        && let Some(index) = this.local_tab_index(&path)
                    {
                        this.remove_tab(index, window, cx);
                    }
                    this.update_worktree_list(list);
                } else {
                    this.open(vec![path], window, cx);
                }
            },
        );
    }

    pub(super) fn can_manage_worktrees(&self, repo: &Repository) -> bool {
        !self.busy
            && repo.is_local()
            && self.tree().is_some_and(|tree| tree.repo.same_location(repo))
    }

    fn update_worktree_list(&mut self, list: Result<WorktreeList>) {
        let list = match list {
            Ok(list) => Arc::new(list),
            Err(error) => {
                self.error = Some(format!(
                    "Worktree changed, but the list could not be refreshed: {error:#}"
                ));
                return;
            }
        };
        for tab in self.tabs.iter_mut().filter_map(|tab| tab.loaded_mut()) {
            let catalog = &mut tab.tree.catalog;
            if catalog.worktrees.as_ref().is_some_and(|old| old.common_dir == list.common_dir) {
                Arc::make_mut(catalog).worktrees = Some(list.clone());
            }
        }
    }
}
