use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use anyhow::Context as _;
use chrono::Utc;
use gitui_rs::{
    git::{
        SyncTargets,
        github::actions::{CiCommit, CiQuery, CiStatus, CiTarget},
    },
    settings::CiScope,
};
use gpui::{AsyncApp, BackgroundExecutor, Context, Task, WeakEntity};

use super::{Catalog, Workspace};

const PARALLEL_QUERIES: usize = 4;

#[derive(Default)]
pub(super) struct CiBadges {
    context: Option<(CiScope, String, Arc<SyncTargets>)>,
    target: Option<CiTarget>,
    by_commit: HashMap<String, CiBadge>,
    pushed: Option<String>,
}

#[derive(PartialEq, Eq)]
pub(super) struct CiBadge {
    pub(super) status: CiStatus,
    pub(super) url: String,
    expires_at: Option<i64>,
}

impl CiBadges {
    pub(super) fn get(&self, id: &str, now: i64) -> Option<&CiBadge> {
        self.by_commit.get(id).filter(|badge| badge.expires_at.is_none_or(|time| now < time))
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

    fn record(&mut self, id: &str, result: anyhow::Result<Option<CiBadge>>) -> bool {
        match result {
            Ok(Some(badge)) if self.by_commit.get(id) != Some(&badge) => {
                self.by_commit.insert(id.to_owned(), badge);
                true
            }
            Ok(None) => self.by_commit.remove(id).is_some(),
            _ => false,
        }
    }

    fn expire(&mut self, now: i64) -> Option<i64> {
        self.by_commit.retain(|_, badge| badge.expires_at.is_none_or(|time| now < time));
        self.by_commit.values().filter_map(|badge| badge.expires_at).min()
    }
}

impl Catalog {
    pub(super) fn ci_branch_changed(&self, next: &Self) -> bool {
        self.head != next.head
            || self.status.local_branch() != next.status.local_branch()
            || self.sync != next.sync
    }
}

impl Workspace {
    pub(super) fn ci_branch_changed(&self, next: &Catalog) -> bool {
        self.tree().is_some_and(|tree| tree.catalog.ci_branch_changed(next))
    }

    pub(super) fn refresh_ci(&mut self, cx: &mut Context<Self>) {
        self.start_ci_refresh(None, cx);
    }

    pub(super) fn start_ci_refresh(&mut self, pushed: Option<String>, cx: &mut Context<Self>) {
        self.ci_job.take();
        let scope = self.settings.ci_scope;
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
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
        if tab.ci.context.is_none() {
            return;
        }
        if pushed.is_some() {
            tab.ci.pushed = pushed;
        }
        let repo = tab.tree.repo.clone();
        let executor = cx.background_executor().clone();
        self.ci_job = Some(cx.spawn(async move |this, cx| {
            let prepared = executor
                .spawn(async move { CiQuery::prepare(&repo, scope, Utc::now().timestamp()) })
                .await;
            match prepared {
                Ok(Some(query)) => load_badges(&this, cx, Arc::new(query)).await,
                Ok(None) => {
                    let _ = update_badges(&this, cx, |ci| {
                        ci.target = None;
                        ci.pushed = None;
                        ci.by_commit.clear();
                        ((), true)
                    });
                }
                Err(_) => {}
            }
            expire_badges(&this, cx).await;
        }));
    }
}

async fn load_badges(this: &WeakEntity<Workspace>, cx: &mut AsyncApp, query: Arc<CiQuery>) {
    let Ok(pushed) = update_badges(this, cx, |ci| {
        ci.select(query.target(), query.commits());
        (ci.pushed.clone(), true)
    }) else {
        return;
    };
    let retry = pushed.as_ref().map(|id| {
        let this = this.clone();
        let query = query.clone();
        let id = id.clone();
        cx.spawn(async move |cx| retry_badge(&this, cx, query, &id).await)
    });
    let executor = cx.background_executor().clone();
    let commits: Vec<_> =
        query.commits().iter().filter(|c| Some(&c.id) != pushed.as_ref()).collect();
    for batch in commits.chunks(PARALLEL_QUERIES - usize::from(retry.is_some())) {
        let jobs: Vec<_> = batch.iter().map(|c| request(&executor, &query, c)).collect();
        for (commit, job) in batch.iter().zip(jobs) {
            let result = job.await;
            if record(this, cx, &query, commit, result).is_err() {
                return;
            }
        }
    }
    if let Some(retry) = retry {
        retry.await;
    }
}

fn request(
    executor: &BackgroundExecutor,
    query: &Arc<CiQuery>,
    commit: &CiCommit,
) -> Task<anyhow::Result<Option<CiStatus>>> {
    let query = query.clone();
    let id = commit.id.clone();
    executor.spawn(async move { query.status(&id) })
}

async fn retry_badge(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    query: Arc<CiQuery>,
    id: &str,
) {
    let Some(commit) = query.commits().iter().find(|c| c.id == id) else { return };
    let executor = cx.background_executor().clone();
    let result = wait_for_run(
        async || request(&executor, &query, commit).await,
        async |delay| executor.timer(delay).await,
    )
    .await;
    let _ = update_badges(this, cx, |ci| {
        ci.pushed = None;
        ((), ci.record(id, badge(&query, commit, result)))
    });
}

async fn wait_for_run(
    mut read: impl AsyncFnMut() -> anyhow::Result<Option<CiStatus>>,
    mut wait: impl AsyncFnMut(Duration),
) -> anyhow::Result<Option<CiStatus>> {
    for seconds in [2, 4, 8] {
        match read().await {
            Ok(None) => wait(Duration::from_secs(seconds)).await,
            result => return result,
        }
    }
    read().await
}

fn badge(
    query: &CiQuery,
    commit: &CiCommit,
    result: anyhow::Result<Option<CiStatus>>,
) -> anyhow::Result<Option<CiBadge>> {
    result.map(|status| {
        status.map(|status| CiBadge {
            status,
            url: query.checks_url(&commit.id),
            expires_at: commit.expires_at,
        })
    })
}

fn record(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    query: &CiQuery,
    commit: &CiCommit,
    result: anyhow::Result<Option<CiStatus>>,
) -> anyhow::Result<()> {
    update_badges(this, cx, |ci| ((), ci.record(&commit.id, badge(query, commit, result))))
}

fn update_badges<T>(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
    update: impl FnOnce(&mut CiBadges) -> (T, bool),
) -> anyhow::Result<T> {
    this.update(cx, |this, cx| {
        let tab = this.tabs.get_mut(this.active).context("No active repository")?;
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
