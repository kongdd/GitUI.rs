use std::sync::Arc;

use anyhow::Result;
use gitui_rs::git::{Change, ChangedFile, Repository, history::HistoryFilter};
use gitui_rs::patch::Previews;
use gpui_interactions::RangeSelection;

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
    pub(super) file_selection: RangeSelection,
    pub(super) detail_file: Option<usize>,
}

impl Worktree {
    pub(super) fn load(repo: Repository, filter: HistoryFilter) -> Result<Self> {
        Self::load_with_page(repo, filter, Catalog::initial_page)
    }

    pub(super) fn load_with_page(
        repo: Repository,
        filter: HistoryFilter,
        select: impl FnOnce(&Catalog) -> Page,
    ) -> Result<Self> {
        let catalog = Catalog::load(&repo, filter, None)?;
        let page = select(&catalog);
        let files = match page {
            Page::Working => Vec::new(),
            Page::Commit(index) => repo.commit_files(&catalog.commits[index])?,
        };
        Ok(Self::new(repo, Arc::new(catalog), page, files))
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
            file_selection: RangeSelection::default(),
            detail_file: None,
        }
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

    pub(super) fn preview_job(
        &self,
        index: usize,
    ) -> impl FnOnce() -> Result<FilePreview> + Send + 'static {
        let repo = self.repo.clone();
        let catalog = self.catalog.clone();
        let page = self.page;
        let files = self.commit_files.clone();
        move || match page {
            Page::Working => FilePreview::working(&repo, &catalog.status.changes[index]),
            Page::Commit(commit) => {
                FilePreview::committed(&repo, &catalog.commits[commit], &files[index])
            }
        }
    }
}
