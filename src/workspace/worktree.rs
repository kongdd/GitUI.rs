use std::{path::Path, sync::Arc};

use anyhow::Result;
use gitui_rs::git::{Area, Change, ChangedFile, LineStats, Repository, history::HistoryFilter};
use gitui_rs::patch::Previews;

use super::{
    catalog::Catalog,
    preview::{CachedPreview, FilePreview},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Working,
    Commit(usize),
}

#[derive(Clone)]
pub(super) struct Worktree {
    pub(super) repo: Repository,
    pub(super) catalog: Arc<Catalog>,
    pub(super) page: Page,
    pub(super) commit_files: Arc<[ChangedFile]>,
    pub(super) previews: Previews<CachedPreview>,
    pub(super) detail_file: Option<usize>,
}

impl Worktree {
    pub(super) fn load(repo: Repository, filter: HistoryFilter) -> Result<Self> {
        let catalog = Catalog::load(&repo, filter, None)?;
        let mut tree = Self::from_catalog(repo, catalog);
        if let Page::Commit(index) = tree.page {
            tree.commit_files = tree.repo.commit_files(&tree.catalog.commits[index])?.into();
        }
        Ok(tree)
    }

    pub(super) fn from_catalog(repo: Repository, catalog: Catalog) -> Self {
        let page = catalog.initial_page();
        let files = match page {
            Page::Working => Vec::new(),
            Page::Commit(index) => catalog.commits[index].files.clone(),
        };
        Self::new(repo, Arc::new(catalog), page, files)
    }

    pub(super) fn new(
        repo: Repository,
        catalog: Arc<Catalog>,
        page: Page,
        files: Vec<ChangedFile>,
    ) -> Self {
        Self {
            repo,
            catalog,
            page,
            commit_files: files.into(),
            previews: Previews::with_fold_cache(|preview| matches!(preview, FilePreview::Text(_))),
            detail_file: None,
        }
    }

    pub(super) fn commit_totals(&self) -> Option<LineStats> {
        LineStats::total(self.commit_files.iter())
    }

    pub(super) fn file_count(&self) -> usize {
        match self.page {
            Page::Working => self.catalog.status.changes.len(),
            Page::Commit(_) => self.commit_files.len(),
        }
    }

    pub(super) fn file(&self, index: usize) -> (&ChangedFile, Option<&Change>) {
        match self.page {
            Page::Working => {
                let change = &self.catalog.status.changes[index];
                (&change.file, Some(change))
            }
            Page::Commit(_) => (&self.commit_files[index], None),
        }
    }

    pub(super) fn review_editor_root(&self, change: Option<&Change>) -> Option<&Path> {
        let change = change?;
        // Only these diffs use the working file for their new-side line numbers.
        (self.repo.is_local()
            && matches!(change.area, Area::Working | Area::Untracked)
            && change.file.code != 'D')
            .then(|| self.repo.root())
    }

    pub(super) fn preview_job(
        &self,
        index: usize,
    ) -> impl FnOnce() -> Result<FilePreview> + Send + 'static {
        let repo = self.repo.clone();
        let catalog = self.catalog.clone();
        let path = self.file(index).0.path.clone();
        let page = self.page;
        move || match page {
            Page::Working => FilePreview::working(&repo, &catalog.status.changes[index]),
            Page::Commit(commit) => {
                repo.commit_patch(&catalog.commits[commit], &path).map(FilePreview::Text)
            }
        }
    }
}
