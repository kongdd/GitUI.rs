use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap, HashSet},
    future::poll_fn,
    path::{Path, PathBuf},
    pin::pin,
    sync::Arc,
    task::Poll,
    time::Duration,
};

use anyhow::Context as _;
use async_channel::{Receiver, RecvError, Sender};
use chrono::Utc;
use futures_util::{StreamExt, stream};
use gitui_rs::{
    git::{
        SyncTargets,
        github::actions::{
            CheckAccessError, CiCache, CiCacheFile, CiChecks, CiCommit, CiQuery, CiSummary,
            CiTarget,
        },
    },
    settings::CiScope,
};
use gpui::{AsyncApp, BackgroundExecutor, Context, Task, WeakEntity};

use super::{Catalog, Tab, Workspace};

const PARALLEL_QUERIES: usize = 4;
const CI_POLL_SECONDS: i64 = 30;
const CI_RECHECK_DELAYS: &[i64] = &[30, 60, 120, 120];

#[derive(Default)]
pub(super) struct CiBadges {
    context: Option<(CiScope, String, Arc<SyncTargets>)>,
    target: Option<CiTarget>,
    by_commit: HashMap<String, CiBadge>,
    errors: BTreeMap<String, CiIssue>,
    pushed: Option<String>,
    refresh: Option<Sender<String>>,
}

#[derive(PartialEq, Eq)]
pub(super) struct CiIssue {
    pub(super) message: String,
    pub(super) desktop: bool,
}

#[derive(PartialEq, Eq)]
pub(super) struct CiBadge {
    pub(super) summary: CiSummary,
    pub(super) url: String,
    expires_at: Option<i64>,
    poll: Option<CiPoll>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CiPoll {
    at: i64,
    remaining: Option<&'static [i64]>,
}

impl CiPoll {
    fn pending(now: i64) -> Self {
        Self { at: now + CI_POLL_SECONDS, remaining: None }
    }

    fn recheck(now: i64, delays: &'static [i64]) -> Option<Self> {
        let (&delay, remaining) = delays.split_first()?;
        Some(Self { at: now + delay, remaining: Some(remaining) })
    }

    fn advance(self, now: i64) -> Option<Self> {
        if now < self.at {
            return Some(self);
        }
        match self.remaining {
            Some(delays) => Self::recheck(now, delays),
            None => Some(Self::pending(now)),
        }
    }
}

impl CiBadges {
    pub(super) fn get(&self, id: &str, now: i64) -> Option<&CiBadge> {
        self.by_commit.get(id).filter(|badge| badge.expires_at.is_none_or(|time| now < time))
    }

    fn poll_at(&self, id: &str, now: i64) -> Option<i64> {
        self.get(id, now)?.poll.map(|poll| poll.at)
    }

    fn poll_plan<'a>(&self, commits: &'a [CiCommit], now: i64) -> (Vec<&'a CiCommit>, Option<i64>) {
        let mut due = Vec::new();
        let mut next = None;
        for commit in commits {
            if let Some(at) = self.poll_at(&commit.id, now) {
                if at <= now {
                    due.push(commit);
                } else {
                    next = Some(next.map_or(at, |current: i64| current.min(at)));
                }
            }
        }
        (due, next)
    }

    fn select(&mut self, target: &CiTarget, commits: &[CiCommit]) {
        if self.target.as_ref() != Some(target) {
            self.target = Some(target.clone());
            self.by_commit.clear();
        }
        let ids: HashSet<_> = commits.iter().map(|commit| commit.id.as_str()).collect();
        self.by_commit.retain(|id, _| ids.contains(id.as_str()));
        if self.pushed.as_deref().is_some_and(|id| !ids.contains(id)) {
            self.pushed = None;
        }
    }

    fn needs_query(
        &mut self,
        query: &CiQuery,
        commit: &CiCommit,
        cache: &CiCache,
        now: i64,
        force: bool,
    ) -> bool {
        if self.pushed.as_ref() == Some(&commit.id) {
            return false;
        }
        if let Some(at) = self.poll_at(&commit.id, now) {
            return force || now >= at;
        }
        let Some(cached) = cache.get(&commit.id, commit.is_head, now) else { return true };
        self.record(&commit.id, badge(query, commit, Ok(cached.summary)), now);
        force
    }

    pub(super) fn issue(&self) -> Option<&CiIssue> {
        self.errors.values().find(|issue| issue.desktop).or_else(|| self.errors.values().next())
    }

    fn record(&mut self, id: &str, result: anyhow::Result<Option<CiBadge>>, now: i64) -> bool {
        let mut previous = self.by_commit.get_mut(id);
        let poll = previous.as_mut().and_then(|badge| {
            badge.poll = badge.poll.and_then(|poll| poll.advance(now));
            badge.poll
        });
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                let desktop = error.downcast_ref::<CheckAccessError>().is_some_and(|e| e.desktop);
                let issue = CiIssue { message: error.to_string(), desktop };
                let changed = self.errors.get(id) != Some(&issue);
                self.errors.insert(id.to_owned(), issue);
                return changed;
            }
        };
        let recovered = self.errors.remove(id).is_some();
        let Some(mut badge) = result else {
            return self.by_commit.remove(id).is_some() || recovered;
        };
        badge.poll = if badge.summary.pending {
            Some(CiPoll::pending(now))
        } else if self.pushed.as_deref() == Some(id)
            || previous.as_ref().is_some_and(|badge| badge.summary.pending)
        {
            // Providers such as Codecov can publish checks after the workflow has finished.
            CiPoll::recheck(now, CI_RECHECK_DELAYS)
        } else {
            poll
        };
        if previous.as_deref() == Some(&badge) {
            return recovered;
        }
        self.by_commit.insert(id.to_owned(), badge);
        true
    }

    fn expire(&mut self, now: i64) -> Option<i64> {
        self.by_commit.retain(|_, badge| badge.expires_at.is_none_or(|time| now < time));
        self.by_commit.values().filter_map(|badge| badge.expires_at).min()
    }
}

impl Catalog {
    pub(super) fn ci_branch_changed(&self, next: &Self) -> bool {
        self.status_pending != next.status_pending
            || self.head != next.head
            || self.status.local_branch() != next.status.local_branch()
            || self.sync != next.sync
    }
}

impl Workspace {
    pub(super) fn ci_branch_changed(&self, next: &Catalog) -> bool {
        self.tree().is_some_and(|tree| tree.catalog.ci_branch_changed(next))
    }

    pub(super) fn request_ci_desktop(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.tab() else { return };
        let Some(target) = tab.ci.target.clone() else { return };
        let repo = tab.tree.repo.clone();
        let task = cx.background_executor().spawn(async move {
            let result = target.request_desktop(&repo);
            (target, result)
        });
        cx.spawn(async move |this, cx| {
            let (target, result) = task.await;
            let _ = this.update(cx, |this, cx| {
                let Some(tab) = this.tab_mut() else { return };
                if tab.ci.target.as_ref() != Some(&target) {
                    return;
                }
                match result {
                    Ok(()) => this.refresh_ci(cx),
                    Err(err) => {
                        for issue in tab.ci.errors.values_mut().filter(|issue| issue.desktop) {
                            issue.message = err.to_string();
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn refresh_ci(&mut self, cx: &mut Context<Self>) {
        self.start_ci_refresh(None, false, cx);
    }

    pub(super) fn push_complete(
        &mut self,
        tab_id: gpui::EntityId,
        pushed: &Catalog,
        cx: &mut Context<Self>,
    ) {
        let active = self.tab().is_some_and(|tab| tab.message.entity_id() == tab_id);
        if active {
            self.sync_status = Some("Push complete");
        }
        let Some(tab) = self.tab_by_id(tab_id).filter(|tab| tab.tree.catalog.sync == pushed.sync)
        else {
            return;
        };
        if active {
            self.start_ci_refresh(pushed.head.clone(), false, cx);
        } else {
            tab.ci.pushed = pushed.head.clone();
        }
    }

    pub(super) fn refresh_ci_commit(&self, id: &str) {
        if let Some(tx) = self.tab().and_then(|tab| tab.ci.refresh.as_ref()) {
            let _ = tx.try_send(id.to_owned());
        }
    }

    pub(super) fn start_ci_refresh(
        &mut self,
        pushed: Option<String>,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        self.ci_job.take();
        let scope = self.settings.ci_scope;
        let Some(tab) = self.tabs.get_mut(self.active).and_then(super::ProjectTab::loaded_mut)
        else {
            return;
        };
        let catalog = &tab.tree.catalog;
        let context = catalog
            .status
            .local_branch()
            .filter(|_| scope != CiScope::Off)
            .map(|branch| (scope, branch.to_owned(), catalog.sync.clone()));
        if tab.ci.context != context {
            tab.ci = CiBadges { context, ..Default::default() };
            cx.notify();
        }
        let Some((_, branch, sync)) = tab.ci.context.clone() else { return };
        if pushed.is_some() {
            tab.ci.pushed = pushed;
        }
        let repo = tab.tree.repo.clone();
        let cache_path =
            self.session_path.as_ref().map(|path| path.with_file_name("ci-checks-cache.json"));
        let cache = cache_path
            .clone()
            .map(|path| cx.background_executor().spawn(async move { CiCacheFile::load(&path) }));
        // The first page can have a HEAD before its remote metadata is ready.
        let head = catalog.head.clone().filter(|_| !catalog.status_pending);
        let prepared = cx.background_executor().spawn(async move {
            let now = Utc::now().timestamp();
            let query = match head {
                Some(head) => CiQuery::prepare_at(&repo, scope, now, &branch, &sync, &head),
                None => CiQuery::prepare(&repo, scope, now),
            }?;
            let Some(query) = query else { return Ok::<_, anyhow::Error>(None) };
            let cache = match cache {
                Some(file) => file.await.take(query.target()),
                None => CiCache::default(),
            };
            Ok(Some((query, cache)))
        });
        let (tx, refresh) = async_channel::unbounded();
        tab.ci.refresh = Some(tx);
        self.ci_job = Some(cx.spawn(async move |this, cx| {
            let poll = match prepared.await {
                Ok(Some((query, cache))) => {
                    let query = Arc::new(query);
                    load_badges(&this, cx, &query, cache, cache_path.as_deref(), force).await;
                    let this = this.clone();
                    Some(cx.spawn(async move |cx| {
                        poll_checks(&this, cx, &query, cache_path.as_deref(), refresh).await
                    }))
                }
                Ok(None) => {
                    let _ = update_badges(&this, cx, |ci| {
                        ci.errors.clear();
                        ci.target = None;
                        ci.pushed = None;
                        ci.by_commit.clear();
                        ((), true)
                    });
                    None
                }
                Err(error) => {
                    let _ = update_badges(&this, cx, |ci| {
                        let issue =
                            CiIssue { message: format!("GitHub Actions: {error}"), desktop: false };
                        ci.errors.insert(String::new(), issue);
                        ((), true)
                    });
                    None
                }
            };
            expire_badges(&this, cx).await;
            if let Some(poll) = poll {
                poll.await;
            }
        }));
    }
}

fn prioritize_visible<'a>(commits: &mut [&CiCommit], visible: impl Iterator<Item = &'a str>) {
    let order: HashMap<_, _> = visible.enumerate().map(|(i, id)| (id, i)).collect();
    commits.sort_by_key(|commit| order.get(commit.id.as_str()).copied().unwrap_or(usize::MAX));
}

impl Tab {
    fn prioritize_ci(&self, commits: &mut [&CiCommit]) {
        let scroll = &self.history_scroll;
        let catalog = &self.tree.catalog;
        let header = 1 + usize::from(catalog.filter.search.is_some());
        let start = scroll.top_item().saturating_sub(header);
        let end = (scroll.bottom_item() + 1).saturating_sub(header);
        let rows = catalog.commits.iter().take(end).skip(start);
        prioritize_visible(commits, rows.map(|commit| commit.id()));
    }
}

async fn load_badges(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    query: &Arc<CiQuery>,
    cache: CiCache,
    cache_path: Option<&Path>,
    force: bool,
) {
    let Ok((pushed, mut commits)) = update_badges(this, cx, |ci| {
        ci.errors.clear();
        ci.select(query.target(), query.commits());
        let now = Utc::now().timestamp();
        let commits: Vec<_> = query
            .commits()
            .iter()
            .filter(|commit| ci.needs_query(query, commit, &cache, now, force))
            .collect();
        ((ci.pushed.clone(), commits), true)
    }) else {
        return;
    };
    let _ = this.read_with(cx, |workspace, _| {
        if let Some(tab) = workspace.tab() {
            tab.prioritize_ci(&mut commits);
        }
    });
    let retry = pushed.map(|id| {
        let this = this.clone();
        let query = query.clone();
        let cache_path = cache_path.map(Path::to_owned);
        cx.spawn(async move |cx| retry_badge(&this, cx, query, &id, cache_path.as_deref()).await)
    });
    let parallelism = PARALLEL_QUERIES - usize::from(retry.is_some());
    if load_commits(this, cx, query, &commits, parallelism, cache_path).await.is_err() {
        return;
    }
    if let Some(retry) = retry {
        retry.await;
    }
}

async fn load_commits(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    query: &Arc<CiQuery>,
    commits: &[&CiCommit],
    parallelism: usize,
    cache_path: Option<&Path>,
) -> anyhow::Result<()> {
    let executor = cx.background_executor().clone();
    // A batch shares one anonymous quota. Drain in-flight requests but start no new ones.
    let limited = Cell::new(false);
    let live = commits
        .iter()
        .take_while(|_| !limited.get())
        .copied()
        .filter(|commit| commit.expires_at.is_none_or(|end| Utc::now().timestamp() < end));
    let mut jobs = stream::iter(live)
        .map(|commit| {
            let job = request(&executor, query, commit);
            async move { (commit, job.await) }
        })
        .buffer_unordered(parallelism);
    let mut results = Vec::with_capacity(parallelism);
    while let Some((commit, result)) = jobs.next().await {
        match &result {
            Ok(checks) => results.push((commit.id.clone(), *checks)),
            Err(error) if error.downcast_ref::<CheckAccessError>().is_some_and(|e| e.limited) => {
                limited.set(true);
            }
            Err(_) => {}
        }
        record(this, cx, query, commit, result.map(CiChecks::summary))?;
        if results.len() == parallelism {
            save_cache(&executor, cache_path, query.target(), std::mem::take(&mut results)).await;
        }
    }
    save_cache(&executor, cache_path, query.target(), results).await;
    Ok(())
}

async fn poll_checks(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    query: &Arc<CiQuery>,
    cache_path: Option<&Path>,
    refresh: Receiver<String>,
) {
    let plan = |ci: &mut CiBadges| (ci.poll_plan(query.commits(), Utc::now().timestamp()), false);
    let mut requested = None;
    while let Ok((mut due, next)) = update_badges(this, cx, plan) {
        if let Some(id) = requested.take().or_else(|| refresh.try_recv().ok())
            && let Some(commit) = query.commits().iter().find(|commit| commit.id == id)
            && !due.iter().any(|due| due.id == id)
        {
            due.insert(0, commit);
        }
        if due.is_empty() {
            let timer = next.map(|at| {
                let delay = at.saturating_sub(Utc::now().timestamp()).max(0) as u64;
                cx.background_executor().timer(Duration::from_secs(delay))
            });
            let Ok(id) = wait_for_refresh(&refresh, timer).await else { return };
            requested = id;
        } else if load_commits(this, cx, query, &due, PARALLEL_QUERIES, cache_path).await.is_err() {
            return;
        }
    }
}

async fn wait_for_refresh(
    refresh: &Receiver<String>,
    timer: Option<Task<()>>,
) -> Result<Option<String>, RecvError> {
    let Some(timer) = timer else { return refresh.recv().await.map(Some) };
    let mut timer = pin!(timer);
    let mut refresh = pin!(refresh.recv());
    poll_fn(|cx| match refresh.as_mut().poll(cx) {
        Poll::Ready(result) => Poll::Ready(result.map(Some)),
        Poll::Pending => timer.as_mut().poll(cx).map(|()| Ok(None)),
    })
    .await
}

fn request(
    executor: &BackgroundExecutor,
    query: &Arc<CiQuery>,
    commit: &CiCommit,
) -> Task<anyhow::Result<CiChecks>> {
    let query = query.clone();
    let id = commit.id.clone();
    executor.spawn(async move { query.checks(&id) })
}

async fn retry_badge(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    query: Arc<CiQuery>,
    id: &str,
    cache_path: Option<&Path>,
) {
    let Some(commit) = query.commits().iter().find(|c| c.id == id) else { return };
    let executor = cx.background_executor().clone();
    let result = wait_for_run(
        async || request(&executor, &query, commit).await,
        async |delay| executor.timer(delay).await,
    )
    .await;
    let checks = result.as_ref().ok().copied();
    let result = result.map(CiChecks::summary);
    let _ = update_badges(this, cx, |ci| {
        let changed = ci.record(id, badge(&query, commit, result), Utc::now().timestamp());
        ci.pushed = None;
        ((), changed)
    });
    if let Some(checks) = checks {
        save_cache(&executor, cache_path, query.target(), vec![(id.to_owned(), checks)]).await;
    }
}

async fn save_cache(
    executor: &BackgroundExecutor,
    path: Option<&Path>,
    target: &CiTarget,
    results: Vec<(String, CiChecks)>,
) {
    let Some(path) = path.filter(|_| !results.is_empty()).map(PathBuf::from) else { return };
    let target = target.clone();
    let _ = executor
        .spawn(async move { CiCache::update(&path, &target, results, Utc::now().timestamp()) })
        .await;
}

async fn wait_for_run(
    mut read: impl AsyncFnMut() -> anyhow::Result<CiChecks>,
    mut wait: impl AsyncFnMut(Duration),
) -> anyhow::Result<CiChecks> {
    for seconds in [2, 4, 8] {
        match read().await {
            Ok(CiChecks::Missing | CiChecks::Empty) => wait(Duration::from_secs(seconds)).await,
            result => return result,
        }
    }
    read().await
}

fn badge(
    query: &CiQuery,
    commit: &CiCommit,
    result: anyhow::Result<Option<CiSummary>>,
) -> anyhow::Result<Option<CiBadge>> {
    if commit.expires_at.is_some_and(|end| Utc::now().timestamp() >= end) {
        return Ok(None);
    }
    result.map(|summary| {
        summary.map(|summary| CiBadge {
            summary,
            url: query.checks_url(&commit.id),
            expires_at: commit.expires_at,
            poll: None,
        })
    })
}

fn record(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    query: &CiQuery,
    commit: &CiCommit,
    result: anyhow::Result<Option<CiSummary>>,
) -> anyhow::Result<()> {
    update_badges(this, cx, |ci| {
        ((), ci.record(&commit.id, badge(query, commit, result), Utc::now().timestamp()))
    })
}

fn update_badges<T>(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    update: impl FnOnce(&mut CiBadges) -> (T, bool),
) -> anyhow::Result<T> {
    this.update(cx, |this, cx| {
        let tab = this.tab_mut().context("No active repository")?;
        let (value, changed) = update(&mut tab.ci);
        if changed {
            cx.notify();
        }
        Ok(value)
    })?
}

async fn expire_badges(this: &WeakEntity<Workspace>, cx: &mut AsyncApp) {
    while let Ok(Some(next)) = update_badges(this, cx, |ci| {
        let count = ci.by_commit.len();
        let next = ci.expire(Utc::now().timestamp());
        (next, ci.by_commit.len() != count)
    }) {
        let delay = next.saturating_sub(Utc::now().timestamp()).max(0) as u64;
        cx.background_executor().timer(Duration::from_secs(delay)).await;
    }
}

#[cfg(test)]
#[path = "../../tests/workspace/ci.rs"]
mod tests;
