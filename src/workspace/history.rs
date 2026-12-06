use std::sync::Arc;

use anyhow::{Context as _, Result};
use gitui_rs::git::{
    CommitSummary, Repository,
    history::{BranchAction, BranchSearch, CommitAction, HistoryBranch, HistoryFilter, ResetMode},
};
use gpui::{
    App, AppContext, ClipboardItem, Context, PromptLevel, SharedString, Window, prelude::*,
};
use gpui_component::{
    WindowExt,
    input::{Input, InputState, Textarea, TextareaState},
};

use super::{Catalog, Workspace, Worktree};

#[derive(Clone)]
pub(super) struct HistoryTarget {
    pub repo: Repository,
    pub catalog: Arc<Catalog>,
    pub index: usize,
}

impl HistoryTarget {
    pub fn commit(&self) -> &CommitSummary {
        &self.catalog.commits[self.index]
    }

    pub fn branches(&self) -> Vec<HistoryBranch> {
        self.catalog
            .locations
            .iter()
            .flat_map(|group| group.branches())
            .filter(|branch| branch.id == self.commit().id())
            .collect()
    }
}

#[derive(Clone)]
pub(super) enum HistoryRequest {
    Commit(CommitAction),
    Branch(BranchAction, HistoryBranch),
    HideBranches,
    ShowBranches,
}

impl Workspace {
    pub(super) fn history_request(
        &mut self,
        target: HistoryTarget,
        request: HistoryRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || !self.tree().is_some_and(|tree| tree.repo.root() == target.repo.root()) {
            return;
        }
        match &request {
            HistoryRequest::Commit(CommitAction::Copy) => copy(target.commit().id(), cx),
            HistoryRequest::Branch(BranchAction::Copy, branch) => copy(&branch.name, cx),
            HistoryRequest::Commit(CommitAction::EditMessage) => {
                self.edit_commit_message(target, window, cx)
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
        if let Some((title, placeholder, initial, button)) = request.input() {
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
                target,
                request,
            );
        } else if let Some((title, detail, button)) = request.warning(&target) {
            let answer =
                window.prompt(PromptLevel::Warning, &title, Some(&detail), &["Cancel", button], cx);
            cx.spawn_in(window, async move |this, cx| {
                if answer.await.ok() == Some(1) {
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.apply_history(target, request, "", window, cx)
                    });
                }
            })
            .detach();
        } else {
            self.apply_history(target, request, "", window, cx);
        }
    }

    fn edit_commit_message(
        &mut self,
        target: HistoryTarget,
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
                    target,
                    HistoryRequest::Commit(CommitAction::EditMessage),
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
        let Some(tree) = self.tree().filter(|tree| tree.repo.root() == target.repo.root()) else {
            return;
        };
        if let HistoryRequest::Branch(BranchAction::Search, branch) = request {
            let query = value.to_owned();
            self.history_filter(window, cx, |filter| {
                filter.search = Some(BranchSearch { branch, query })
            });
            return;
        }
        let filter = tree.catalog.filter.clone();
        let value = value.to_owned();
        self.run(
            window,
            cx,
            move || {
                let error = request.apply(&target, &value).err();
                let tree = Worktree::load(target.repo, filter, None)
                    .context("Refresh failed; use ⌘R to reload.")?;
                Ok((tree, error))
            },
            |this, (tree, error), _, _| {
                this.replace_tree(tree);
                this.error = error.map(|error| format!("{error:#}"));
            },
        );
    }

    pub(super) fn history_filter(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut HistoryFilter),
    ) {
        let Some(tree) = self.tree() else { return };
        let (repo, mut filter) = (tree.repo.clone(), tree.catalog.filter.clone());
        edit(&mut filter);
        self.replace(window, cx, false, move || Worktree::load(repo, filter, None));
    }
}

impl HistoryRequest {
    fn input(&self) -> Option<(String, &'static str, String, &'static str)> {
        Some(match self {
            Self::Commit(CommitAction::CreateBranch) => {
                ("Create Branch".into(), "Branch name", String::new(), "Create")
            }
            Self::Commit(CommitAction::CreateTag) => {
                ("Create Tag".into(), "Tag name", String::new(), "Create")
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
            Self::Commit(CommitAction::Reset(mode)) => (
                format!("Reset {}?", target.catalog.status.branch),
                if *mode == ResetMode::Hard {
                    "This discards staged and unstaged changes and may remove untracked files in the way.".into()
                } else {
                    format!("Move the branch to {}.", &target.commit().id()[..8])
                },
                "Reset",
            ),
            Self::Branch(BranchAction::Delete, branch) => (
                format!("Delete {}?", branch.name),
                if branch.remote {
                    "This deletes the branch on the remote."
                } else {
                    "Git will refuse to delete an unmerged branch."
                }
                .into(),
                "Delete",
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
    target: HistoryTarget,
    request: HistoryRequest,
) {
    let workspace = cx.weak_entity();
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let (workspace, value, target, request) =
            (workspace.clone(), value.clone(), target.clone(), request.clone());
        dialog.title(title.clone()).confirm().ok_text(button).child(field()).on_ok(
            move |_, window, cx| {
                let value = value(cx);
                let value = value.trim();
                if value.is_empty() {
                    return false;
                }
                let _ = workspace.update(cx, |this, cx| {
                    this.apply_history(target.clone(), request.clone(), value, window, cx)
                });
                true
            },
        )
    });
}

fn copy(value: &str, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(value.to_owned()));
}
