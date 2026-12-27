use std::{path::Path, sync::Arc, time::Duration};

use anyhow::Result;
use gitui_rs::git::{Change, RefreshScope, Repository, Status, Watch};
use gpui::{App, AsyncApp, BackgroundExecutor, Context, ScrollHandle, WeakEntity};

use super::{
    Catalog, FilePreview, Page, Summary, Tab, Workspace, Worktree, projects::HistoryPreload,
};

#[cfg(test)]
#[path = "../../tests/workspace/refresh.rs"]
mod tests;

const BATCH: Duration = Duration::from_millis(180);
const POLL: Duration = Duration::from_secs(5);

enum Refresh {
    Paths,
    Head,
    History { preloaded: Option<Arc<Catalog>> },
    LineStats,
    Watch(RefreshScope),
    LocalPoll,
    SshPoll,
}

impl Refresh {
    fn invalidates_removal(&self, before: &[Change], after: &[Change]) -> bool {
        before != after
            || match self {
                Self::Watch(scope) => after.iter().any(|change| scope.affects(change)),
                Self::Paths => true,
                _ => false,
            }
    }

    fn affects(&self, change: &Change) -> bool {
        match self {
            Self::Watch(scope) => scope.affects(change),
            Self::Paths | Self::LocalPoll | Self::SshPoll => true,
            Self::Head | Self::History { .. } | Self::LineStats => false,
        }
    }
}

impl Workspace {
    pub(super) fn refresh_ssh_refs(&self, repo: Repository, cx: &Context<Self>) {
        cx.spawn(async move |this, cx| {
            let _ = reload(&this, cx, &repo, Refresh::Watch(RefreshScope::Repository)).await;
        })
        .detach();
    }

    pub(super) fn refresh_active(&self, cx: &Context<Self>) {
        let Some(tree) = self.tree() else { return };
        let repo = tree.repo.clone();
        cx.spawn(async move |this, cx| {
            let _ = activate(&this, cx, &repo, Some(Refresh::Paths), None).await;
        })
        .detach();
    }

    pub(super) fn watch_active(&mut self, cx: &Context<Self>) {
        let interval = self.settings.ssh_refresh_interval();
        self.watch = self.tabs.get_mut(self.active).and_then(|project| {
            let history = project.history_preload.clone();
            let tab = project.loaded_mut()?;
            let repo = tab.tree.repo.clone();
            if repo.is_local() {
                return Some(cx.spawn(async move |this, cx| {
                    let _ = watch(this, cx, repo, history).await;
                }));
            }
            let initial = tab.ssh_initial_refresh();
            Some(cx.spawn(async move |this, cx| {
                let _ = watch_ssh(this, cx, repo, initial, interval).await;
            }))
        });
    }
}

async fn watch(
    this: WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    repo: Repository,
    history: Option<HistoryPreload>,
) -> Result<()> {
    let executor = cx.background_executor().clone();
    let watch = executor
        .spawn({
            let repo = repo.clone();
            async move { Watch::native(&repo).ok().flatten() }
        })
        .await;

    // Also catch changes made while this tab was inactive or the watch was starting.
    activate(&this, cx, &repo, Some(Refresh::Paths), history.as_ref()).await?;
    if let Some(load) = history {
        this.update(cx, |this, _| {
            if let Some(tab) = this.tabs.get_mut(this.active)
                && tab.history_preload.as_ref().is_some_and(|task| task.ptr_eq(&load))
            {
                tab.history_preload = None;
            }
        })?;
    }
    while let Some(refresh) = next_refresh(watch.as_ref(), &executor).await {
        reload(&this, cx, &repo, refresh).await?;
    }
    Ok(())
}

async fn watch_ssh(
    this: WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    repo: Repository,
    initial: Option<Refresh>,
    interval: Option<Duration>,
) -> Result<()> {
    // Catch changes made while the tab was inactive, even with polling disabled.
    activate(&this, cx, &repo, initial, None).await?;
    if let Some(interval) = interval {
        poll_worktree(this, cx, repo, interval).await?;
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

async fn next_refresh(watch: Option<&Watch>, executor: &BackgroundExecutor) -> Option<Refresh> {
    let Some(watch) = watch else {
        // A Git refresh is cheaper than recursively scanning a mounted worktree.
        executor.timer(POLL).await;
        return Some(Refresh::LocalPoll);
    };
    while watch.ready().await {
        executor.timer(BATCH).await;
        if let Some(scope) = watch.take_pending() {
            return Some(Refresh::Watch(scope));
        }
    }
    None
}

async fn activate(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    repo: &Repository,
    first: Option<Refresh>,
    history: Option<&HistoryPreload>,
) -> Result<()> {
    // Even a running preload can take seconds. Publish the visible page first.
    if let Some(first) = first
        && !reload(this, cx, repo, first).await?
    {
        return Ok(());
    }
    let preloaded = match history {
        Some(load) => load.clone().await.ok().map(Arc::new),
        None => None,
    };
    if reload(this, cx, repo, Refresh::History { preloaded }).await?
        && this.read_with(cx, |this, _| {
            this.tree().is_some_and(|tree| tree.catalog.status.has_changes())
        })?
    {
        reload(this, cx, repo, Refresh::LineStats).await?;
    }
    Ok(())
}

async fn reload(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    repo: &Repository,
    refresh: Refresh,
) -> Result<bool> {
    let executor = cx.background_executor().clone();
    let refresh = Arc::new(refresh);
    loop {
        let (busy, before) = this.read_with(cx, |this, _| {
            let before = this
                .tree()
                .filter(|tree| tree.repo.same_location(repo))
                .map(|tree| tree.catalog.clone());
            (this.busy, before)
        })?;
        let Some(before) = before else { return Ok(false) };
        if !busy {
            let catalog = executor
                .spawn({
                    let repo = repo.clone();
                    let before = before.clone();
                    let refresh = refresh.clone();
                    async move { before.refresh(&repo, &refresh) }
                })
                .await;
            let applied = this.update(cx, |this, cx| {
                if this.busy {
                    return None;
                }
                let Some(tab) = this.tab_mut().filter(|tab| tab.tree.repo.same_location(repo))
                else {
                    return Some(false);
                };
                if !Arc::ptr_eq(&before, &tab.tree.catalog) {
                    return None;
                }
                let catalog = match catalog {
                    Ok(catalog) => catalog,
                    Err(error) => {
                        let source = if repo.is_local() { "Repository" } else { "SSH" };
                        let message = format!(
                            "{source} refresh failed; showing the last known state. {error:#}"
                        );
                        if tab.set_refresh_error(message) {
                            cx.notify();
                        }
                        return Some(false);
                    }
                };
                let recovered = catalog.history_loaded
                    && !matches!(*refresh, Refresh::Paths)
                    && tab.refresh_error.take().is_some();
                let selection_changed =
                    refresh.invalidates_removal(&before.status.changes, &catalog.status.changes);
                let refresh_ci = !catalog.status_pending && before.ci_branch_changed(&catalog);
                let refreshed = tab.apply_refresh(catalog, &refresh, cx);
                if refresh_ci {
                    this.refresh_ci(cx);
                }
                let disarmed = selection_changed && this.removal.cancel();
                if refreshed || disarmed || recovered {
                    cx.notify();
                }
                Some(true)
            })?;
            if let Some(applied) = applied {
                return Ok(applied);
            }
        }
        executor.timer(BATCH).await;
    }
}

impl Catalog {
    fn refresh(&self, repo: &Repository, refresh: &Refresh) -> Result<Self> {
        match refresh {
            Refresh::Paths => {
                let mut next = self.with_status(repo.status_paths()?);
                // A new branch must not inherit the old HEAD for amend or CI.
                next.status_pending |= next.status.branch != self.status.branch;
                Ok(next)
            }
            Refresh::Head if !self.history_loaded => self.clone().with_head(repo),
            Refresh::Head => Ok(self.clone()),
            Refresh::History { preloaded } => self.refresh_history(repo, preloaded.as_deref()),
            Refresh::LineStats => Ok(self.with_status(repo.status_stats((*self.status).clone()))),
            Refresh::LocalPoll => Self::load(repo, self.filter.clone(), Some(self)),
            Refresh::SshPoll if !self.history_loaded => Self::load(repo, self.filter.clone(), None),
            Refresh::Watch(RefreshScope::Repository) => {
                let mut catalog = Self::load(repo, self.filter.clone(), None)?;
                if catalog.head == self.head
                    && catalog.locations == self.locations
                    && catalog.shallow_boundary == self.shallow_boundary
                {
                    catalog.history_cache = self.history_cache.clone();
                }
                Ok(catalog)
            }
            _ => Ok(self.with_status(repo.status()?)),
        }
    }
}

impl Tab {
    fn ssh_initial_refresh(&mut self) -> Option<Refresh> {
        if !std::mem::take(&mut self.fresh_ssh_status) {
            return Some(Refresh::Paths);
        }
        // The SSH visit already returned all changed paths in one round trip.
        let catalog = &self.tree.catalog;
        (!catalog.status.has_changes() && catalog.filter.search.is_none()).then_some(Refresh::Head)
    }

    fn set_refresh_error(&mut self, message: String) -> bool {
        if self.refresh_error.as_ref() == Some(&message) {
            return false;
        }
        self.refresh_error = Some(message);
        self.refresh_error_dismissed = false;
        true
    }

    fn apply_refresh(
        &mut self,
        catalog: Catalog,
        refresh: &Refresh,
        cx: &mut Context<Workspace>,
    ) -> bool {
        let before = self.tree.catalog.clone();
        let first_page = matches!(refresh, Refresh::Paths | Refresh::Head);
        if self.provisional_page && (catalog.history_loaded || first_page) {
            let old = self.tree.page;
            let new = catalog.initial_page();
            let same_page = match (old, new) {
                (Page::Commit(i), Page::Commit(j)) => {
                    before.commits[i].id() == catalog.commits[j].id()
                }
                _ => old == new,
            };
            if !same_page {
                self.replace_tree(Worktree::from_catalog(self.tree.repo.clone(), catalog));
                self.provisional_page = first_page;
                self.load_commit_stats(cx);
                return true;
            }
            self.provisional_page = first_page;
        }
        let changed = *before != catalog;
        if changed {
            self.set_catalog(catalog);
        }
        match self.tree.page {
            Page::Working if matches!(refresh, Refresh::History { .. }) => changed,
            Page::Working => {
                self.refresh_working(
                    &before.status,
                    |change| refresh.affects(change),
                    matches!(refresh, Refresh::LocalPoll | Refresh::SshPoll),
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

    pub(super) fn replace_tree(&mut self, tree: Worktree) {
        if self.tree.catalog.commits != tree.catalog.commits || tree.page == Page::Working {
            self.commit_selection = Default::default();
        }
        self.provisional_page = false;
        self.preview_jobs.clear();
        self.commit_stats_job.take();
        self.summary = Summary::new(&tree);
        self.detail_scroll = ScrollHandle::new();
        self.tree = tree;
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
        preview: Option<(usize, Result<FilePreview>)>,
        cx: &mut App,
    ) {
        let before = self.tree.catalog.clone();
        let was_focused = self
            .tree
            .detail_file
            .is_some_and(|index| affected(&before.status.changes[index].file.path));
        self.set_catalog(before.with_status(status));
        self.refresh_working(&before.status, |change| affected(&change.file.path), false);
        if let Some((index, content)) = preview {
            self.tree.previews.expand(index);
            if was_focused {
                self.tree.detail_file = Some(index);
            }
            self.finish_preview(index, content, cx);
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
            tree.file_selection.remap(&rows);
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
        let page = tree.catalog.commit_page(id).unwrap_or(Page::Working);
        if page == tree.page {
            return;
        }
        if page == Page::Working {
            tree.commit_files = Arc::default();
            tree.previews.reset();
            tree.file_selection = Default::default();
            tree.detail_file = None;
            self.preview_jobs.clear();
            self.commit_stats_job.take();
        }
        tree.page = page;
        self.summary = Summary::new(tree);
    }
}
