use std::{path::PathBuf, sync::Arc};

use anyhow::{Context as _, Result};
use gitui_rs::git::{
    CommitSummary, RefGroup, Repository,
    history::{
        BranchAction, BranchDelete, BranchSearch, CommitAction, EditPlan, HistoryBranch,
        HistoryEdit, HistoryFilter, RefScope, ResetMode, can_stage_commit_file,
    },
};
use gpui::{App, AppContext, ClipboardItem, Context, Modifiers, SharedString, Window, prelude::*};
use gpui_component::{
    WindowExt,
    input::{Input, InputState, Textarea, TextareaState},
};

use super::{Catalog, Page, Tab, Workspace, Worktree};

mod tag;
pub(super) use tag::TagTarget;

#[derive(Default)]
pub(super) struct CommitSelection {
    rows: Vec<usize>,
    anchor: Option<usize>,
}

impl CommitSelection {
    pub fn contains(&self, index: usize) -> bool {
        self.rows.contains(&index)
    }

    pub fn for_menu(&self, index: usize) -> Vec<usize> {
        if self.contains(index) { self.rows.clone() } else { vec![index] }
    }

    fn click(&mut self, current: Option<usize>, index: usize, extend: bool, toggle: bool) -> Page {
        if extend {
            let anchor = *self.anchor.get_or_insert(current.unwrap_or(index));
            self.rows = (anchor.min(index)..=anchor.max(index)).collect();
        } else if toggle {
            if self.rows.is_empty() {
                self.rows.extend(current);
            }
            if let Some(position) = self.rows.iter().position(|&row| row == index) {
                self.rows.remove(position);
                self.anchor = current.filter(|&row| row != index).or(self.rows.last().copied());
                return self.anchor.map_or(Page::Working, Page::Commit);
            }
            self.rows.push(index);
            self.anchor = Some(index);
        } else {
            self.rows = vec![index];
            self.anchor = Some(index);
        }
        Page::Commit(index)
    }
}

#[derive(Clone)]
pub(super) struct HistoryTarget {
    pub repo: Repository,
    pub catalog: Arc<Catalog>,
    pub index: usize,
}

impl HistoryTarget {
    pub fn for_stage_file(tree: &Worktree) -> Option<Self> {
        let Page::Commit(index) = tree.page else { return None };
        let catalog = &tree.catalog;
        (catalog.history_loaded
            && can_stage_commit_file(
                catalog.commits.get(index),
                catalog.head.as_deref(),
                &catalog.status,
                catalog.operation,
            ))
        .then(|| Self { repo: tree.repo.clone(), catalog: catalog.clone(), index })
    }

    pub fn commit(&self) -> &CommitSummary {
        &self.catalog.commits[self.index]
    }

    pub fn branches(&self) -> Vec<HistoryBranch> {
        self.catalog
            .commit_refs(self.index)
            .filter_map(|(group, reference)| group.branch(reference))
            .collect()
    }
}

#[derive(Clone)]
pub(super) enum HistoryRequest {
    Commit(CommitAction),
    StageFile(PathBuf),
    Edit(EditPlan),
    Branch(BranchAction, HistoryBranch),
    HideBranches,
    ShowBranches,
}

impl Tab {
    pub(super) fn scroll_to_commit(&self, index: usize) {
        let header = 1 + usize::from(self.tree.catalog.filter.search.is_some());
        self.history_scroll.scroll_to_item(index + header);
    }
}

impl Workspace {
    pub(super) fn select_history(
        &mut self,
        page: Page,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let Some(tab) = self.tab_mut() else { return };
        let current = match tab.tree.page {
            Page::Commit(index) => Some(index),
            Page::Working => None,
        };
        let page = match page {
            Page::Commit(index) => {
                tab.commit_selection.click(current, index, modifiers.shift, modifiers.secondary(cx))
            }
            Page::Working => {
                tab.commit_selection = CommitSelection::default();
                Page::Working
            }
        };
        self.navigate(page, window, cx);
        cx.notify();
    }

    pub(super) fn focus_tag(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(tree) = self.tree() else { return };
        let Some(tag) = RefGroup::find_tag(&tree.catalog.locations, name) else { return };
        if let Some(index) = tree.catalog.commits.iter().position(|commit| tag.points_to(commit)) {
            self.focus_tag_commit(index, window, cx);
            return;
        }

        let (repo, catalog, tag) = (tree.repo.clone(), tree.catalog.clone(), tag.clone());
        let mut filter = catalog.filter.clone();
        filter.search = None;
        filter.through_tag = Some(name.to_owned());
        self.run(
            window,
            cx,
            move || catalog.with_visibility(&repo, filter),
            move |this, catalog, window, cx| {
                if let Some(index) = catalog.commits.iter().position(|commit| tag.points_to(commit))
                {
                    this.tab_mut().unwrap().apply_visibility(catalog);
                    this.focus_tag_commit(index, window, cx);
                } else {
                    this.error = Some("The tagged commit was not found.".into());
                }
            },
        );
    }

    fn focus_tag_commit(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tab().unwrap().scroll_to_commit(index);
        self.select_history(Page::Commit(index), Modifiers::default(), window, cx);
        self.focus.focus(window, cx);
    }

    pub(super) fn history_request(
        &mut self,
        target: HistoryTarget,
        request: HistoryRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || !self.tree().is_some_and(|tree| tree.repo.same_location(&target.repo)) {
            return;
        }
        match &request {
            HistoryRequest::Commit(CommitAction::Copy) => copy(target.commit().id(), cx),
            HistoryRequest::Branch(BranchAction::Copy, branch) => copy(&branch.name, cx),
            HistoryRequest::Edit(plan) if plan.action() == HistoryEdit::Message => {
                self.edit_commit_message(target, request, window, cx)
            }
            HistoryRequest::HideBranches => {
                self.history_filter(window, cx, |filter| filter.hide(target.branches()))
            }
            HistoryRequest::ShowBranches => {
                self.history_filter(window, cx, HistoryFilter::show_all)
            }
            _ => self.prepare_history_action(target, request, window, cx),
        }
    }

    fn prepare_history_action(
        &mut self,
        target: HistoryTarget,
        request: HistoryRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((title, placeholder, initial, button)) = request.input(&target) {
            let input = cx.new(|cx| {
                let mut input =
                    InputState::new(window, cx).placeholder(placeholder).default_value(initial);
                input.select_all(window, cx);
                input
            });
            let state = input.clone();
            input_dialog(
                window,
                cx,
                (title, button),
                move || Input::new(&input).aria_label(placeholder),
                move |cx| state.read(cx).value(),
                move |this, value, window, cx| {
                    this.apply_history(target.clone(), request.clone(), value, window, cx);
                },
            );
        } else if let Some((title, detail, button)) = request.warning(&target) {
            Self::confirm(&title, &detail, button, window, cx, move |this, window, cx| {
                this.apply_history(target, request, "", window, cx);
            });
        } else {
            self.apply_history(target, request, "", window, cx);
        }
    }

    fn edit_commit_message(
        &mut self,
        target: HistoryTarget,
        request: HistoryRequest,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (repo, id) = (target.repo.clone(), target.commit().id().to_owned());
        self.run(
            window,
            cx,
            move || repo.commit_message(&id),
            move |_, message, window, cx| {
                let input = cx.new(|cx| {
                    TextareaState::new(window, cx).default_value(message).auto_grow(3, 10)
                });
                let state = input.clone();
                input_dialog(
                    window,
                    cx,
                    ("Edit Commit Message".into(), "Save"),
                    move || Textarea::new(&input).aria_label("Commit message"),
                    move |cx| state.read(cx).value(),
                    move |this, value, window, cx| {
                        this.apply_history(target.clone(), request.clone(), value, window, cx);
                    },
                );
            },
        );
    }

    fn apply_history(
        &mut self,
        target: HistoryTarget,
        request: HistoryRequest,
        value: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tree().is_some_and(|tree| tree.repo.same_location(&target.repo)) {
            return;
        }
        if let HistoryRequest::Branch(action, branch) = &request
            && matches!(action, BranchAction::Delete | BranchAction::ForceDelete)
            && !branch.remote
        {
            let (branch, force) = (branch.clone(), *action == BranchAction::ForceDelete);
            self.delete_local_branch(target, branch, force, window, cx);
            return;
        }
        if let HistoryRequest::Branch(BranchAction::Search, branch) = request {
            let query = value.to_owned();
            self.history_filter(window, cx, |filter| {
                filter.through_tag = None;
                filter.search = Some(BranchSearch { branch, query });
            });
            return;
        }
        let value = value.to_owned();
        self.run_history(target.repo.clone(), window, cx, move || request.apply(&target, &value));
    }

    fn delete_local_branch(
        &mut self,
        target: HistoryTarget,
        branch: HistoryBranch,
        force: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tree().is_some_and(|tree| tree.repo.same_location(&target.repo)) {
            return;
        }
        let Some(tree) = self.tree() else { return };
        let filter = tree.catalog.filter.clone();
        let tab = self.tab().unwrap().message.entity_id();
        let repo = target.repo.clone();
        let command = if force { "git update-ref --no-deref -d" } else { "git branch -d" };
        let offer_force = !force;
        let work_branch = branch.clone();
        self.run_command(
            command,
            window,
            cx,
            move || {
                let outcome = repo.delete_branch(&work_branch, force);
                let tree =
                    Worktree::load(repo, filter).context("Refresh failed; use ⌘R to reload.")?;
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
                                this.delete_local_branch(target, branch, true, window, cx);
                            },
                        );
                    }
                    Ok(BranchDelete::NotFullyMerged) => this.command_failed(
                        tab,
                        super::Command::Other(command),
                        anyhow::anyhow!("The branch is not fully merged."),
                        window,
                        cx,
                    ),
                    Err(error) => {
                        this.command_failed(tab, super::Command::Other(command), error, window, cx)
                    }
                }
            },
        );
    }

    pub(super) fn rebase_control(
        &mut self,
        abort: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tree) = self.tree().filter(|_| !self.busy) else {
            return;
        };
        let repo = tree.repo.clone();
        if !abort {
            return self.run_rebase(repo, false, window, cx);
        }
        Self::confirm(
            "Abort rebase?",
            "This restores the original branch and discards changes made during the rebase.",
            "Abort Rebase",
            window,
            cx,
            move |this, window, cx| this.run_rebase(repo, true, window, cx),
        );
    }

    fn run_rebase(
        &mut self,
        repo: Repository,
        abort: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let work = repo.clone();
        self.run_history(repo, window, cx, move || work.finish_history_rebase(abort));
    }

    fn run_history(
        &mut self,
        repo: Repository,
        window: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<()> + Send + 'static,
    ) {
        let Some(tree) = self.tree().filter(|tree| tree.repo.same_location(&repo)) else {
            return;
        };
        let filter = tree.catalog.filter.clone();
        let tab = self.tab().unwrap().message.entity_id();
        self.run_command(
            "Refresh history",
            window,
            cx,
            move || {
                let error = work().err();
                let tree =
                    Worktree::load(repo, filter).context("Refresh failed; use ⌘R to reload.")?;
                Ok((tree, error))
            },
            move |this, (tree, error), window, cx| {
                let refresh_ci = this.ci_branch_changed(&tree.catalog);
                this.replace_tree(tree);
                if refresh_ci {
                    this.refresh_ci(cx);
                }
                if let Some(error) = error {
                    this.command_failed(
                        tab,
                        super::Command::Other("Edit history"),
                        error,
                        window,
                        cx,
                    );
                }
            },
        );
    }

    pub(super) fn toggle_location(
        &mut self,
        title: &'static str,
        scope: &RefScope,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tree) = self.tree() else { return };
        let locations = tree.catalog.locations.clone();
        if let Some(group) = locations.iter().find(|group| group.title == title) {
            self.history_filter(window, cx, |filter| filter.toggle_visibility(group, scope));
        }
    }

    pub(super) fn history_filter(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut HistoryFilter),
    ) {
        let Some(tree) = self.tree() else { return };
        let (repo, catalog) = (tree.repo.clone(), tree.catalog.clone());
        let mut filter = catalog.filter.clone();
        edit(&mut filter);
        if filter == catalog.filter {
            return;
        }
        if filter.search != catalog.filter.search {
            self.replace(window, cx, "Filter history", false, false, move || {
                Worktree::load(repo, filter)
            });
            return;
        }
        self.run(
            window,
            cx,
            move || catalog.with_visibility(&repo, filter),
            |this, catalog, _, cx| {
                let tab = this.tabs[this.active].loaded_mut().unwrap();
                this.settings.set_hidden_branches(&tab.tree.repo, &catalog.filter.hidden);
                tab.apply_visibility(catalog);
                this.settings_dirty = true;
                this.save_settings(cx);
            },
        );
    }
}

impl HistoryRequest {
    fn input(
        &self,
        target: &HistoryTarget,
    ) -> Option<(String, &'static str, String, &'static str)> {
        Some(match self {
            Self::Commit(CommitAction::CreateBranch) => {
                ("Create Branch".into(), "Branch name", String::new(), "Create")
            }
            Self::Commit(CommitAction::CreateTag) => {
                ("Create Tag".into(), "Tag name", String::new(), "Create")
            }
            Self::Branch(BranchAction::CreateLocal, branch) => {
                let remotes = target.catalog.sync.remotes();
                let name = branch.remote_parts(remotes.iter().map(String::as_str));
                (
                    format!("Create Local Branch from {}", branch.name),
                    "Local branch name",
                    name.map_or_else(String::new, |(_, name)| name.to_owned()),
                    "Create and Checkout",
                )
            }
            Self::Branch(BranchAction::Rename, branch) => {
                (format!("Rename {}", branch.name), "Branch name", branch.name.clone(), "Rename")
            }
            Self::Branch(BranchAction::SetUpstream, branch) => (
                format!("Set Upstream for {}", branch.name),
                "Remote-tracking branch (e.g. origin/main)",
                String::new(),
                "Set Upstream",
            ),
            Self::Branch(BranchAction::Search, branch) => (
                format!("Search {}", branch.name),
                "Commit message contains…",
                String::new(),
                "Search",
            ),
            _ => return None,
        })
    }

    fn warning(&self, target: &HistoryTarget) -> Option<(String, String, &'static str)> {
        Some(match self {
            Self::Edit(plan) => (
                format!("{}?", plan.action().label()),
                format!(
                    "This rewrites the history of {}. Other branches are not changed.",
                    target.catalog.status.branch
                ),
                "Rewrite History",
            ),
            Self::StageFile(path) => (
                "Move File to Staged?".into(),
                format!(
                    "Rewrite the latest local commit and move the changes for {} to Staged. Existing edits are kept.\n\nThe remote is not changed. If the commit was pushed, updating the remote requires a separate push --force-with-lease.",
                    path.display()
                ),
                "Move to Staged",
            ),
            Self::Commit(CommitAction::Reset(mode)) => (
                format!("Reset {}?", target.catalog.status.branch),
                if *mode == ResetMode::Hard {
                    "This discards staged and unstaged changes and may remove untracked files in the way.".into()
                } else {
                    format!("Move the branch to {}.", &target.commit().id()[..8])
                },
                "Reset",
            ),
            Self::Branch(BranchAction::Delete, branch) if branch.remote => (
                format!("Delete Remote Branch {}?", branch.name),
                "This deletes the branch on the remote. Local branches are not changed.".into(),
                "Delete",
            ),
            Self::Branch(BranchAction::Delete, branch) => (
                format!("Delete Branch {}?", branch.name),
                "This removes only the local branch. Git refuses to delete it if it is not fully merged, and then offers a force delete."
                    .into(),
                "Delete",
            ),
            Self::Branch(BranchAction::ForceDelete, branch) => (
                format!("Force Delete Branch {}?", branch.name),
                "This removes only the local branch, even if it is not fully merged. Commits that are not reachable from another branch or tag may be lost. Remote branches are not changed."
                    .into(),
                "Force Delete",
            ),
            _ => return None,
        })
    }

    fn apply(self, target: &HistoryTarget, value: &str) -> Result<()> {
        let repo = &target.repo;
        match self {
            Self::Commit(action) => repo.act_on_commit(
                action,
                target.commit().id(),
                target.catalog.head.as_deref(),
                target.catalog.status.local_branch(),
                value,
            ),
            Self::StageFile(path) => repo.stage_commit_file(
                target.commit().id(),
                target.catalog.status.local_branch().context("No current branch to rewrite.")?,
                &path,
            ),
            Self::Edit(plan) => repo.edit_history(&plan, value),
            Self::Branch(action, branch) => repo.act_on_branch(action, &branch, value),
            _ => unreachable!("only Git actions run here"),
        }
    }
}

fn input_dialog<E: IntoElement>(
    window: &mut Window,
    cx: &mut Context<Workspace>,
    (title, button): (String, &'static str),
    field: impl Fn() -> E + 'static,
    value: impl Fn(&App) -> SharedString + Clone + 'static,
    submit: impl Fn(&mut Workspace, &str, &mut Window, &mut Context<Workspace>) + Clone + 'static,
) {
    let workspace = cx.weak_entity();
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let (workspace, value, submit) = (workspace.clone(), value.clone(), submit.clone());
        dialog.title(title.clone()).confirm().ok_text(button).child(field()).on_ok(
            move |_, window, cx| {
                let value = value(cx);
                let value = value.trim();
                if value.is_empty() {
                    return false;
                }
                let _ = workspace.update(cx, |this, cx| submit(this, value, window, cx));
                true
            },
        )
    });
}

fn copy(value: &str, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(value.to_owned()));
}
