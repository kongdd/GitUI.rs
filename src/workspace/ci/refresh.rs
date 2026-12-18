//! One cancellable job per active tab. Only the background executor runs Git and gh.
use std::{
    path::{Path, PathBuf},
    pin::pin,
    sync::Arc,
    time::Duration,
};

use anyhow::Context as _;
use async_channel::{Receiver, RecvError};
use chrono::Utc;
use futures_util::{
    StreamExt,
    future::{Either, select},
    stream::FuturesUnordered,
};
use gitui_rs::git::github::actions::{
    CheckAccessError, CiCache, CiCacheFile, CiChecks, CiCommit, CiQuery, CiTarget,
};
use gpui::{AsyncApp, BackgroundExecutor, Context, Task, WeakEntity};

use super::{CiBadges, Workspace, prioritize};
use crate::workspace::Tab;

const PARALLEL_QUERIES: usize = 4;

pub(super) fn start(
    tab: &mut Tab,
    cache_path: Option<PathBuf>,
    force: bool,
    cx: &mut Context<Workspace>,
) -> Option<Task<()>> {
    let prepared = prepare(tab, cache_path.clone(), cx.background_executor())?;
    let (tx, refresh) = async_channel::unbounded();
    tab.ci.refresh = Some(tx);
    Some(cx.spawn(async move |this, cx| {
        let prepared = prepared.await;
        let Ok(Some((query, cache))) = prepared else {
            let _ = update_badges(&this, cx, |ci| {
                if let Err(error) = prepared {
                    ci.setup_error = Some(format!("GitHub Actions: {error}"));
                } else {
                    ci.clear();
                }
                ((), true)
            });
            return;
        };
        let query = Arc::new(query);
        let path = cache_path.as_deref();
        load_badges(&this, cx, &query, cache, path, force).await;
        poll_checks(&this, cx, &query, path, refresh).await;
    }))
}

type Prepared = anyhow::Result<Option<(CiQuery, CiCache)>>;

fn prepare(
    tab: &Tab,
    path: Option<PathBuf>,
    executor: &BackgroundExecutor,
) -> Option<Task<Prepared>> {
    let (scope, branch, sync) = tab.ci.context.clone()?;
    let repo = tab.tree.repo.clone();
    let catalog = &tab.tree.catalog;
    // The first page can have a HEAD before its remote metadata is ready.
    let head = catalog.head.clone().filter(|_| !catalog.status_pending);
    let cache = path.map(|path| executor.spawn(async move { CiCacheFile::load(&path) }));
    let clock = executor.clone();
    Some(executor.spawn(async move {
        let read = || {
            let now = Utc::now().timestamp();
            match &head {
                Some(head) => CiQuery::prepare_at(&repo, scope, now, &branch, &sync, head),
                None => CiQuery::prepare(&repo, scope, now),
            }
        };
        let query = retry_setup(read, move |delay| clock.timer(delay)).await?;
        let Some(query) = query else { return Ok(None) };
        let cache = match cache {
            Some(file) => file.await.take(query.target()),
            None => CiCache::default(),
        };
        Ok(Some((query, cache)))
    }))
}

// A failed SSH probe is transient; a successful None means no CI is configured.
pub(super) async fn retry_setup<F: Future<Output = ()>>(
    mut read: impl FnMut() -> anyhow::Result<Option<CiQuery>>,
    mut wait: impl FnMut(Duration) -> F,
) -> anyhow::Result<Option<CiQuery>> {
    for seconds in [2, 4, 8] {
        if let Ok(query) = read() {
            return Ok(query);
        }
        wait(Duration::from_secs(seconds)).await;
    }
    read()
}

impl Tab {
    fn prioritize_ci(&self, commits: &mut [&CiCommit]) {
        let scroll = &self.history_scroll;
        let catalog = &self.tree.catalog;
        let header = 1 + usize::from(catalog.filter.search.is_some());
        let start = scroll.top_item().saturating_sub(header);
        let end = (scroll.bottom_item() + 1).saturating_sub(header);
        let rows = catalog.commits.iter().take(end).skip(start);
        prioritize(commits, self.ci.pushed.as_deref(), rows.map(|commit| commit.id()));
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
    let _ = load_commits(this, cx, query, &commits, pushed.as_deref(), cache_path).await;
}

async fn load_commits(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    query: &Arc<CiQuery>,
    commits: &[&CiCommit],
    pushed: Option<&str>,
    cache_path: Option<&Path>,
) -> anyhow::Result<()> {
    let executor = cx.background_executor().clone();
    let mut live = commits
        .iter()
        .copied()
        .filter(|commit| commit.expires_at.is_none_or(|end| Utc::now().timestamp() < end));
    let mut jobs = FuturesUnordered::new();
    let mut reset = None;
    let mut results = Vec::with_capacity(PARALLEL_QUERIES);
    loop {
        while reset.is_none() && jobs.len() < PARALLEL_QUERIES {
            let Some(commit) = live.next() else { break };
            jobs.push(request(&executor, query, commit, pushed == Some(commit.id.as_str())));
        }
        let Some((commit, result)) = jobs.next().await else { break };
        match &result {
            Ok(checks) => results.push((commit.id.clone(), *checks)),
            Err(error) => reset = reset.max(CheckAccessError::reset_at(error)),
        }
        update_badges(this, cx, |ci| {
            let changed =
                ci.apply(query, commit, result.map(CiChecks::summary), Utc::now().timestamp());
            ((), changed)
        })?;
        if results.len() == PARALLEL_QUERIES || pushed == Some(commit.id.as_str()) {
            save_cache(&executor, cache_path, query.target(), std::mem::take(&mut results)).await;
        }
    }
    // Resume skipped commits as well as failed ones after the quota resets.
    if let Some(retry_at) = reset {
        update_badges(this, cx, |ci| {
            ci.defer(live, retry_at);
            ((), false)
        })?;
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
    let plan = |ci: &mut CiBadges| {
        let now = Utc::now().timestamp();
        let (expires, changed) = ci.expire(query.commits(), now);
        let (due, poll) = ci.poll_plan(query.commits(), now);
        ((due, expires.into_iter().chain(poll).min()), changed)
    };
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
        } else if load_commits(this, cx, query, &due, None, cache_path).await.is_err() {
            return;
        }
    }
}

async fn wait_for_refresh(
    refresh: &Receiver<String>,
    timer: Option<Task<()>>,
) -> Result<Option<String>, RecvError> {
    let Some(timer) = timer else { return refresh.recv().await.map(Some) };
    match select(pin!(refresh.recv()), pin!(timer)).await {
        Either::Left((id, _)) => id.map(Some),
        Either::Right(_) => Ok(None),
    }
}

async fn request<'a>(
    executor: &BackgroundExecutor,
    query: &Arc<CiQuery>,
    commit: &'a CiCommit,
    pushed: bool,
) -> (&'a CiCommit, anyhow::Result<CiChecks>) {
    let read = async || {
        let query = query.clone();
        let id = commit.id.clone();
        executor.spawn(async move { query.checks(&id) }).await
    };
    let result = if pushed {
        wait_for_run(read, async |delay| executor.timer(delay).await).await
    } else {
        read().await
    };
    (commit, result)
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

pub(super) async fn wait_for_run(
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
