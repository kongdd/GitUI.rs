use std::{path::Path, sync::Arc, time::Duration};

use anyhow::Result;
use gitui_rs::{
    git::{Change, RefreshScope, Repository, Status, Watch},
    patch::Patch,
};
use gpui::{AsyncApp, BackgroundExecutor, Context, WeakEntity};

use super::{Catalog, Page, Summary, Tab, Workspace};

const BATCH: Duration = Duration::from_millis(180);
const POLL: Duration = Duration::from_secs(5);

enum Refresh {
    Watch(RefreshScope),
    SshPoll,
}

impl Refresh {
    fn affects(&self, change: &Change) -> bool {
        match self {
            Self::Watch(scope) => scope.affects(change),
            Self::SshPoll => true,
        }
    }
}

impl Workspace {
    pub(super) fn watch_active(&mut self, cx: &Context<Self>) {
        self.watch = self.tree().and_then(|tree| {
            let repo = tree.repo.clone();
            if repo.is_local() {
                return Some(cx.spawn(async move |this, cx| {
                    let _ = watch(this, cx, repo).await;
                }));
            }
            let interval = self.settings.ssh_refresh_interval()?;
            Some(cx.spawn(async move |this, cx| {
                let _ = poll_worktree(this, cx, repo, interval).await;
            }))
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
    reload(&this, cx, &repo, Refresh::Watch(RefreshScope::Repository)).await?;
    while let Some(scope) = next_refresh(watch.as_ref(), &executor).await {
        reload(&this, cx, &repo, Refresh::Watch(scope)).await?;
    }
    Ok(())
}

pub(super) async fn poll_worktree(
    this: WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    repo: Repository,
    interval: Duration,
) -> Result<()> {
    let executor = cx.background_executor().clone();
    loop {
        executor.timer(interval).await;
        reload(&this, cx, &repo, Refresh::SshPoll).await?;
    }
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
    refresh: Refresh,
) -> Result<()> {
    let executor = cx.background_executor().clone();
    let load_history = matches!(refresh, Refresh::Watch(RefreshScope::Repository));
    loop {
        let (busy, before) = this.read_with(cx, |this, _| {
            let before = this
                .tree()
                .filter(|tree| tree.repo.same_location(repo))
                .map(|tree| tree.catalog.clone());
            (this.busy, before)
        })?;
        let Some(before) = before else { return Ok(()) };
        if !busy {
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
                let Some(tab) = this.tab_mut() else {
                    return true;
                };
                if !tab.tree.repo.same_location(repo) {
                    return true;
                }
                if !Arc::ptr_eq(&before, &tab.tree.catalog) {
                    return false;
                }
                let catalog = match catalog {
                    Ok(catalog) => catalog,
                    Err(error) => {
                        if matches!(refresh, Refresh::SshPoll) && tab.mark_stale(error) {
                            cx.notify();
                        }
                        return true;
                    }
                };
                let recovered = tab.refresh_error.take().is_some();
                let changes = &catalog.status.changes;
                let selection_changed = changes != &before.status.changes
                    || changes.iter().any(|change| refresh.affects(change));
                let refresh_ci = before.ci_branch_changed(&catalog);
                let refreshed = tab.apply_refresh(catalog, &refresh);
                if refresh_ci {
                    this.refresh_ci(cx);
                }
                let disarmed = selection_changed && this.removal.cancel();
                if refreshed || disarmed || recovered {
                    cx.notify();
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
            let mut catalog = Self::load(repo, self.filter.clone())?;
            if catalog.head == self.head && catalog.locations == self.locations {
                catalog.history_cache = self.history_cache.clone();
            }
            Ok(catalog)
        } else {
            Ok(self.with_status(repo.status()?))
        }
    }
}

impl Tab {
    fn mark_stale(&mut self, error: anyhow::Error) -> bool {
        let message = format!("SSH refresh failed; showing the last known state. {error:#}");
        if self.refresh_error.as_ref() == Some(&message) {
            return false;
        }
        self.refresh_error = Some(message);
        true
    }

    fn apply_refresh(&mut self, catalog: Catalog, refresh: &Refresh) -> bool {
        let before = self.tree.catalog.clone();
        let changed = *before != catalog;
        if changed {
            self.set_catalog(catalog);
        }
        match self.tree.page {
            Page::Working => {
                self.refresh_working(
                    &before.status,
                    |change| refresh.affects(change),
                    matches!(refresh, Refresh::SshPoll),
                ) || changed
            }
            Page::Commit(index) if changed => {
                self.refresh_commit(&before, index);
                true
            }
            Page::Commit(_) => false,
        }
    }

    pub(super) fn apply_visibility(&mut self, catalog: Catalog) {
        let before = self.tree.catalog.clone();
        self.set_catalog(catalog);
        if let Page::Commit(index) = self.tree.page {
            self.refresh_commit(&before, index);
        }
    }

    fn set_catalog(&mut self, catalog: Catalog) {
        if self.tree.catalog.commits != catalog.commits {
            self.commit_selection = Default::default();
        }
        self.tree.catalog = Arc::new(catalog);
    }

    pub(super) fn refresh_index(
        &mut self,
        status: Status,
        affected: impl Fn(&Path) -> bool,
        preview: Option<(usize, Result<Patch>)>,
    ) {
        let before = self.tree.catalog.clone();
        let was_focused = self
            .tree
            .detail_file
            .is_some_and(|index| affected(&before.status.changes[index].file.path));
        self.set_catalog(before.with_status(status));
        self.refresh_working(&before.status, |change| affected(&change.file.path), false);
        if let Some((index, patch)) = preview {
            self.tree.previews.expand(index);
            if was_focused {
                self.tree.detail_file = Some(index);
            }
            self.finish_preview(index, patch);
        }
    }

    fn refresh_working(
        &mut self,
        before: &Status,
        affects: impl Fn(&Change) -> bool,
        polling: bool,
    ) -> bool {
        let tree = &mut self.tree;
        let status = &tree.catalog.status;
        let rows = status.previous_rows(before);
        let dirty = |index: usize| {
            affects(&status.changes[index])
                || rows[index].is_some_and(|old| status.changes[index] != before.changes[old])
        };
        let jobs = self.preview_jobs.len();
        // Polling has no path events; keep requests whose diff inputs still match.
        self.preview_jobs.retain(|&index, _| {
            rows.get(index) == Some(&Some(index))
                && if polling {
                    status.changes[index].file.old_path == before.changes[index].file.old_path
                } else {
                    !dirty(index)
                }
        });
        let remapped = rows.len() != before.changes.len()
            || rows.iter().enumerate().any(|(index, &old)| old != Some(index));
        if remapped {
            tree.previews.remap(&rows);
            tree.detail_file =
                tree.detail_file.and_then(|old| rows.iter().position(|&row| row == Some(old)));
        }
        if remapped || status.changes != before.changes {
            self.summary.refresh_working(tree, remapped.then_some(&rows));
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
