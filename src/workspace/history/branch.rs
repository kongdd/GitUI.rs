use std::sync::Arc;

use anyhow::Context as _;
use gitui_rs::git::{
    RefGroup, Repository,
    history::{BranchAction, BranchDelete, BranchSearch, HistoryBranch},
};
use gpui::{Context, Window};

use super::{Workspace, copy, prompt_input};
use crate::workspace::{Catalog, Command, Worktree};

#[derive(Clone)]
pub(in crate::workspace) struct BranchTarget {
    pub repo: Repository,
    pub catalog: Arc<Catalog>,
    pub branch: HistoryBranch,
}

impl Workspace {
    pub(in crate::workspace) fn branch_request(
        &mut self,
        target: BranchTarget,
        action: BranchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || !self.tree().is_some_and(|tree| tree.repo.same_location(&target.repo)) {
            return;
        }
        if action == BranchAction::Copy {
            return copy(&target.branch.name, cx);
        }
        if let Some(prompt) = branch_input(&target.catalog, &target.branch, action) {
            prompt_input(window, cx, prompt, move |this, value, window, cx| {
                this.apply_branch(target.clone(), action, value, window, cx);
            });
        } else if let Some((title, detail, button)) = branch_warning(&target.branch, action) {
            Self::confirm(&title, &detail, button, window, cx, move |this, window, cx| {
                this.apply_branch(target, action, "", window, cx);
            });
        } else {
            self.apply_branch(target, action, "", window, cx);
        }
    }

    pub(in crate::workspace) fn hide_other_branches(
        &mut self,
        branch: &HistoryBranch,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tree) = self.tree() else { return };
        let others: Vec<_> = tree
            .catalog
            .locations
            .iter()
            .flat_map(RefGroup::branches)
            .filter(|other| other.remote != branch.remote || other.name != branch.name)
            .collect();
        self.history_filter(window, cx, |filter| {
            filter.show_all();
            filter.hide(others);
        });
    }

    fn apply_branch(
        &mut self,
        target: BranchTarget,
        action: BranchAction,
        value: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tree().is_some_and(|tree| tree.repo.same_location(&target.repo)) {
            return;
        }
        match action {
            BranchAction::Search => {
                let (branch, query) = (target.branch, value.to_owned());
                self.history_filter(window, cx, |filter| {
                    filter.through_tag = None;
                    filter.search = Some(BranchSearch { branch, query });
                });
            }
            BranchAction::Delete | BranchAction::ForceDelete if !target.branch.remote => {
                let force = action == BranchAction::ForceDelete;
                self.delete_local_branch(target.repo, target.branch, force, window, cx);
            }
            _ => {
                let value = value.to_owned();
                let BranchTarget { repo, branch, .. } = target;
                self.run_history(repo.clone(), window, cx, move || {
                    repo.act_on_branch(action, &branch, &value)
                });
            }
        }
    }

    fn delete_local_branch(
        &mut self,
        repo: Repository,
        branch: HistoryBranch,
        force: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tree().is_some_and(|tree| tree.repo.same_location(&repo)) {
            return;
        }
        let Some(tree) = self.tree() else { return };
        let filter = tree.catalog.filter.clone();
        let tab = self.tab().unwrap().message.entity_id();
        let command = if force { "git update-ref --no-deref -d" } else { "git branch -d" };
        let offer_force = !force;
        let work_branch = branch.clone();
        let work_repo = repo.clone();
        self.run_command(
            command,
            window,
            cx,
            move || {
                let outcome = work_repo.delete_branch(&work_branch, force);
                let tree =
                    Worktree::load(work_repo, filter).context("Refresh failed; use ⌘R to reload.")?;
                Ok((tree, outcome))
            },
            move |this, (tree, outcome), window, cx| {
                let refresh_ci = this.ci_branch_changed(&tree.catalog);
                this.replace_tree(tree);
                if refresh_ci {
                    this.refresh_ci(cx);
                }
                match outcome {
                    Ok(BranchDelete::Deleted) => {}
                    Ok(BranchDelete::NotFullyMerged) if offer_force => {
                        let detail = format!(
                            "The branch {} is not fully merged. Force deleting removes only the local branch; commits that are not reachable from another branch or tag may be lost. Remote branches are not changed.",
                            branch.name
                        );
                        Self::confirm(
                            &format!("Force Delete Branch {}?", branch.name),
                            &detail,
                            "Force Delete",
                            window,
                            cx,
                            move |this, window, cx| {
                                this.delete_local_branch(repo, branch, true, window, cx);
                            },
                        );
                    }
                    Ok(BranchDelete::NotFullyMerged) => this.command_failed(
                        tab,
                        Command::Other(command),
                        anyhow::anyhow!("The branch is not fully merged."),
                        window,
                        cx,
                    ),
                    Err(error) => {
                        this.command_failed(tab, Command::Other(command), error, window, cx)
                    }
                }
            },
        );
    }
}

type BranchInput = (String, &'static str, String, &'static str);

fn branch_input(
    catalog: &Catalog,
    branch: &HistoryBranch,
    action: BranchAction,
) -> Option<BranchInput> {
    match action {
        BranchAction::CreateLocal => {
            let remotes = catalog.sync.remotes();
            let name = branch.remote_parts(remotes.iter().map(String::as_str));
            Some((
                format!("Create Local Branch from {}", branch.name),
                "Local branch name",
                name.map_or_else(String::new, |(_, name)| name.to_owned()),
                "Create and Checkout",
            ))
        }
        BranchAction::Rename => {
            Some((format!("Rename {}", branch.name), "Branch name", branch.name.clone(), "Rename"))
        }
        BranchAction::SetUpstream => Some((
            format!("Set Upstream for {}", branch.name),
            "Remote-tracking branch (e.g. origin/main)",
            String::new(),
            "Set Upstream",
        )),
        BranchAction::Search => Some((
            format!("Search {}", branch.name),
            "Commit message contains…",
            String::new(),
            "Search",
        )),
        _ => None,
    }
}

fn branch_warning(
    branch: &HistoryBranch,
    action: BranchAction,
) -> Option<(String, String, &'static str)> {
    match action {
        BranchAction::Delete if branch.remote => Some((
            format!("Delete Remote Branch {}?", branch.name),
            "This deletes the branch on the remote. Local branches are not changed.".into(),
            "Delete",
        )),
        BranchAction::Delete => Some((
            format!("Delete Branch {}?", branch.name),
            "This removes only the local branch. Git refuses to delete it if it is not fully merged, and then offers a force delete."
                .into(),
            "Delete",
        )),
        BranchAction::ForceDelete => Some((
            format!("Force Delete Branch {}?", branch.name),
            "This removes only the local branch, even if it is not fully merged. Commits that are not reachable from another branch or tag may be lost. Remote branches are not changed."
                .into(),
            "Force Delete",
        )),
        _ => None,
    }
}
