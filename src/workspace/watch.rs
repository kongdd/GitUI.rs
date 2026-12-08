use std::{sync::Arc, time::Duration};

use anyhow::Result;
use gitui_rs::git::{RefreshScope, Repository, Watch};
use gpui::{AsyncApp, BackgroundExecutor, Context, WeakEntity};

use super::{Catalog, Page, Summary, Tab, Workspace};

const BATCH: Duration = Duration::from_millis(180);
const POLL: Duration = Duration::from_secs(5);

impl Workspace {
    pub(super) fn watch_active(&mut self, cx: &Context<Self>) {
        self.watch = self.tree().map(|tree| {
            let repo = tree.repo.clone();
            cx.spawn(async move |this, cx| {
                let _ = watch(this, cx, repo).await;
            })
        });
    }
}

async fn watch(this: WeakEntity<Workspace>, cx: &mut AsyncApp, repo: Repository) -> Result<()> {
    let executor = cx.background_executor().clone();
    let watch = executor
        .spawn({
            let repo = repo.clone();
            async move { Watch::open(&repo, POLL).ok() }
        })
        .await;

    // Also catch changes made while this tab was inactive or the watch was starting.
    reload(&this, cx, &repo, RefreshScope::Repository).await?;
    while let Some(scope) = next_refresh(watch.as_ref(), &executor).await {
        reload(&this, cx, &repo, scope).await?;
    }
    Ok(())
}

async fn next_refresh(
    watch: Option<&Watch>,
    executor: &BackgroundExecutor,
) -> Option<RefreshScope> {
    let Some(watch) = watch else {
        executor.timer(POLL).await;
        return Some(RefreshScope::Repository);
    };
    while watch.ready().await {
        executor.timer(BATCH).await;
        if let Some(scope) = watch.take_pending() {
            return Some(scope);
        }
    }
    None
}

async fn reload(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    repo: &Repository,
    scope: RefreshScope,
) -> Result<()> {
    let executor = cx.background_executor().clone();
    let load_history = matches!(scope, RefreshScope::Repository);
    loop {
        let before = this.read_with(cx, |this, _| {
            this.tree().filter(|_| !this.busy).map(|tree| tree.catalog.clone())
        })?;
        if let Some(before) = before {
            let catalog = executor
                .spawn({
                    let repo = repo.clone();
                    let before = before.clone();
                    async move { before.refresh(&repo, load_history) }
                })
                .await;
            let applied = this.update(cx, |this, cx| {
                if this.busy {
                    return false;
                }
                let Some(tab) = this.tabs.get_mut(this.active) else {
                    return true;
                };
                if !Arc::ptr_eq(&before, &tab.tree.catalog) {
                    return false;
                }
                if let Ok(catalog) = catalog {
                    let changes = &catalog.status.changes;
                    let selection_changed = changes != &before.status.changes
                        || changes.iter().any(|change| scope.affects(change));
                    let refresh_ci = before.ci_branch_changed(&catalog);
                    let refreshed = tab.apply_refresh(catalog, &scope);
                    if refresh_ci {
                        this.refresh_ci(cx);
                    }
                    let disarmed = selection_changed && this.removal.cancel();
                    if refreshed || disarmed {
                        cx.notify();
                    }
                }
                true
            })?;
            if applied {
                return Ok(());
            }
        }
        executor.timer(BATCH).await;
    }
}

impl Catalog {
    fn refresh(&self, repo: &Repository, load_history: bool) -> Result<Self> {
        if load_history {
            Self::load(repo, self.filter.clone())
        } else {
            Ok(self.with_status(repo.status()?))
        }
    }
}

impl Tab {
    fn apply_refresh(&mut self, catalog: Catalog, scope: &RefreshScope) -> bool {
        let before = self.tree.catalog.clone();
        let changed = *before != catalog;
        if changed {
            if before.commits != catalog.commits {
                self.commit_selection = Default::default();
            }
            self.tree.catalog = Arc::new(catalog);
        }
        match self.tree.page {
            Page::Working => self.refresh_working(&before, scope) || changed,
            Page::Commit(index) if changed => {
                self.refresh_commit(&before, index);
                true
            }
            Page::Commit(_) => false,
        }
    }

    fn refresh_working(&mut self, before: &Catalog, scope: &RefreshScope) -> bool {
        let tree = &mut self.tree;
        let status = &tree.catalog.status;
        let rows = status.previous_rows(&before.status);
        let dirty = |index: usize| {
            let change = &status.changes[index];
            scope.affects(change)
                || rows[index].is_some_and(|old| *change != before.status.changes[old])
        };
        let jobs = self.preview_jobs.len();
        self.preview_jobs
            .retain(|&index, _| rows.get(index) == Some(&Some(index)) && !dirty(index));
        if rows.len() != before.status.changes.len()
            || rows.iter().enumerate().any(|(index, &old)| old != Some(index))
        {
            tree.previews.remap(&rows);
            tree.detail_file =
                tree.detail_file.and_then(|old| rows.iter().position(|&row| row == Some(old)));
            self.summary = Summary::new(tree);
        }
        tree.previews.invalidate(dirty) || self.preview_jobs.len() != jobs
    }

    fn refresh_commit(&mut self, before: &Catalog, index: usize) {
        let tree = &mut self.tree;
        let id = before.commits[index].id();
        let page = tree
            .catalog
            .commits
            .iter()
            .position(|commit| commit.id() == id)
            .map_or(Page::Working, Page::Commit);
        if page == tree.page {
            return;
        }
        if page == Page::Working {
            tree.commit_files = Arc::default();
            tree.previews = Default::default();
            tree.detail_file = None;
            self.preview_jobs.clear();
            self.commit_stats_job.take();
        }
        tree.page = page;
        self.summary = Summary::new(tree);
    }
}
