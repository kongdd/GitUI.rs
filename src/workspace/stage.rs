use std::{
    collections::{HashMap, HashSet},
    mem,
    path::PathBuf,
    sync::Arc,
};

use anyhow::{Context as _, Result};
use gitui_rs::{
    git::{Area, Change, HunkAction, IndexAction, Repository, Status},
    patch::Patch,
};
use gpui::{Context, ListOffset, PromptLevel, Window};

use super::{HunkTarget, Page, Summary, Tab, Workspace, Worktree};

type IndexPreview = Option<(usize, Result<Patch>)>;

enum IndexEdit {
    Files(Vec<Change>),
    Hunk(HunkAction, Arc<HunkTarget>),
}

pub(super) enum PendingStage {
    Files(Box<(Worktree, Summary)>),
    Hunk { target: Arc<HunkTarget>, index: usize, anchor: ListOffset },
}

impl PendingStage {
    pub(super) fn hunk(&self) -> Option<&HunkTarget> {
        match self {
            Self::Hunk { target, .. } => Some(target),
            Self::Files(_) => None,
        }
    }
}

impl IndexEdit {
    fn changes(&self) -> &[Change] {
        match self {
            Self::Files(changes) => changes,
            Self::Hunk(_, target) => std::slice::from_ref(&target.change),
        }
    }

    fn stages_files(&self, repo: &Repository) -> bool {
        match self {
            Self::Files(changes) => {
                changes.iter().all(|change| change.action() == Some(IndexAction::Stage))
            }
            Self::Hunk(HunkAction::Stage, target) => {
                repo.is_only_hunk_change(&target.change, &target.patch)
            }
            Self::Hunk(HunkAction::Discard, _) => false,
        }
    }

    fn write(&self, repo: &Repository) -> Result<(Status, IndexPreview)> {
        match self {
            Self::Files(changes) => repo.change_index_batch(changes)?,
            Self::Hunk(action, target) => {
                repo.edit_hunk(&target.change, &target.patch, &target.header, *action)?
            }
        }
        let status =
            repo.status().context("Change written, but refresh failed; use ⌘R to reload.")?;
        let preview = match self.changes() {
            [file] => {
                let area = match self {
                    Self::Files(_) if file.action() == Some(IndexAction::Stage) => Area::Staged,
                    _ => Area::Working,
                };
                let changes = status
                    .changes
                    .iter()
                    .enumerate()
                    .filter(|(_, change)| change.file.path == file.file.path);
                changes
                    .clone()
                    .find(|(_, change)| change.area == area)
                    .or_else(|| changes.into_iter().next())
                    .map(|(index, change)| {
                        let patch = repo
                            .diff_bytes(change)
                            .map(|bytes| Patch::from_bytes(&change.file.path, bytes));
                        (index, patch)
                    })
            }
            _ => None,
        };
        Ok((status, preview))
    }
}

impl Workspace {
    pub(super) fn change_index(
        &mut self,
        changes: Vec<Change>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_index_edit(IndexEdit::Files(changes), window, cx);
    }

    pub(super) fn edit_hunk(
        &mut self,
        action: HunkAction,
        target: Arc<HunkTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || !self.tab().is_some_and(|tab| tab.message.entity_id() == target.tab) {
            return;
        }
        let edit = IndexEdit::Hunk(action, target);
        if action == HunkAction::Stage {
            self.apply_index_edit(edit, window, cx);
            return;
        }
        let response = window.prompt(
            PromptLevel::Warning,
            "Discard this hunk?",
            Some("This permanently removes the selected changes from the working tree."),
            &["Cancel", "Discard Hunk"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if response.await.ok() == Some(1) {
                let _ =
                    this.update_in(cx, |this, window, cx| this.apply_index_edit(edit, window, cx));
            }
        })
        .detach();
    }

    fn apply_index_edit(&mut self, edit: IndexEdit, window: &Window, cx: &mut Context<Self>) {
        if self.busy || edit.changes().is_empty() {
            return;
        }
        let Some(tab) =
            self.tab_mut().filter(|tab| tab.tree.repo.is_local() && tab.tree.page == Page::Working)
        else {
            return;
        };
        if let IndexEdit::Hunk(_, target) = &edit
            && tab.message.entity_id() != target.tab
        {
            return;
        }
        let repo = tab.tree.repo.clone();
        let paths = edit.changes().iter().map(|change| change.file.path.clone()).collect();
        self.pending_stage = if edit.stages_files(&repo) {
            Some(PendingStage::Files(Box::new(tab.preview_stage(&paths))))
        } else if let IndexEdit::Hunk(HunkAction::Stage, target) = &edit {
            tab.preview_stage_hunk(target.clone())
        } else {
            None
        };
        self.index_edit_files = Some(paths.len());
        self.run_result(
            window,
            cx,
            move || edit.write(&repo),
            move |this, result, _, _| {
                this.finish_index_edit(result, &paths);
            },
        );
    }

    fn finish_index_edit(
        &mut self,
        result: Result<(Status, IndexPreview)>,
        paths: &HashSet<PathBuf>,
    ) {
        self.index_edit_files = None;
        let pending = self.pending_stage.take();
        let tab = self.tab_mut().unwrap();
        let projected = match pending {
            Some(PendingStage::Files(original)) => Some(tab.restore_stage(*original)),
            Some(PendingStage::Hunk { index, anchor, .. }) if result.is_err() => {
                tab.summary.remeasure_file(index);
                tab.summary.scroll_to(anchor);
                None
            }
            _ => None,
        };
        match result {
            Ok((status, preview)) => {
                tab.refresh_index(status, |path| paths.contains(path), preview);
                if let Some((tree, summary)) = projected {
                    let rows = tab.tree.catalog.status.previous_rows(&tree.catalog.status);
                    summary.carry_scroll_to(&tab.summary, &rows);
                }
            }
            Err(error) => self.error = Some(format!("{error:#}")),
        }
    }
}

impl Tab {
    fn preview_stage(&mut self, paths: &HashSet<PathBuf>) -> (Worktree, Summary) {
        let before = &self.tree.catalog.status;
        let status = before.preview_stage(paths);
        let mut rows = status.previous_rows(before);
        let mut tree = self.tree.clone();
        tree.catalog = Arc::new(tree.catalog.with_status(status));
        let summary = Summary::new(&tree);
        self.summary.carry_scroll_to(&summary, &rows);

        let sources: HashMap<_, _> = before
            .changes
            .iter()
            .enumerate()
            .filter(|(_, change)| change.action() == Some(IndexAction::Stage))
            .map(|(index, change)| (&change.file.path, index))
            .collect();
        for (row, change) in rows.iter_mut().zip(&tree.catalog.status.changes) {
            if row.is_none() && change.area == Area::Staged {
                *row = sources.get(&change.file.path).copied();
            }
        }
        tree.previews.remap(&rows);
        tree.detail_file = tree.detail_file.and_then(|old| {
            rows.iter().position(|&row| row == Some(old)).or_else(|| {
                let path = &before.changes[old].file.path;
                tree.catalog
                    .status
                    .changes
                    .iter()
                    .position(|change| change.area == Area::Staged && change.file.path == *path)
            })
        });
        if let Some(index) = tree.detail_file {
            tree.previews.expand(index);
        }
        self.restore_stage((tree, summary))
    }

    fn restore_stage(&mut self, (tree, summary): (Worktree, Summary)) -> (Worktree, Summary) {
        self.preview_jobs.clear();
        (mem::replace(&mut self.tree, tree), mem::replace(&mut self.summary, summary))
    }

    fn preview_stage_hunk(&self, target: Arc<HunkTarget>) -> Option<PendingStage> {
        let index =
            self.tree.catalog.status.changes.iter().position(|change| *change == target.change)?;
        let anchor = self.summary.scroll_anchor();
        self.summary.remeasure_file(index);
        Some(PendingStage::Hunk { target, index, anchor })
    }
}
