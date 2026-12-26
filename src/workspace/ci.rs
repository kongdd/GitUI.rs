//! CI state and refresh entry points. Scheduling and I/O live in refresh.
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use async_channel::Sender;
use gitui_rs::{
    git::{
        SyncTargets,
        github::actions::{CheckAccessError, CiCache, CiCommit, CiQuery, CiSummary, CiTarget},
    },
    settings::CiScope,
};
use gpui::Context;

use super::{Catalog, Workspace};

mod refresh;

const CI_POLL_SECONDS: i64 = 30;
const CI_RECHECK_DELAYS: &[i64] = &[30, 60, 120, 120];

#[derive(Default)]
pub(super) struct CiBadges {
    context: Option<(CiScope, String, Arc<SyncTargets>)>,
    target: Option<CiTarget>,
    by_commit: HashMap<String, CiBadge>,
    setup_error: Option<String>,
    dismissed_issue: Option<String>,
    errors: BTreeMap<String, CiFailure>,
    pushed: Option<String>,
    refresh: Option<Sender<String>>,
}

#[derive(Default)]
struct CiFailure {
    message: String,
    retry_at: i64,
    attempts: u8,
}

impl CiFailure {
    fn next(previous: Option<&Self>, error: &anyhow::Error, now: i64) -> Self {
        let attempts = previous.map_or(1, |prev| prev.attempts.saturating_add(1));
        let delay = match attempts {
            1 => 30,
            2 => 60,
            3 => 120,
            _ => 300,
        };
        let retry_at = CheckAccessError::reset_at(error).unwrap_or(now + delay);
        Self { message: error.to_string(), retry_at, attempts }
    }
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
        self.errors.get(id).map(|e| e.retry_at).or_else(|| self.get(id, now)?.poll.map(|p| p.at))
    }

    fn poll_plan<'a>(&self, commits: &'a [CiCommit], now: i64) -> (Vec<&'a CiCommit>, Option<i64>) {
        let mut due = Vec::new();
        let mut next = None;
        for commit in commits {
            if commit.expires_at.is_some_and(|end| now >= end) {
                continue;
            }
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

    fn clear(&mut self) {
        self.setup_error = None;
        self.dismissed_issue = None;
        self.target = None;
        self.pushed = None;
        self.errors.clear();
        self.by_commit.clear();
    }

    fn select(&mut self, target: &CiTarget, commits: &[CiCommit]) {
        self.setup_error = None;
        if self.target.as_ref() != Some(target) {
            self.target = Some(target.clone());
            self.by_commit.clear();
            self.errors.clear();
        }
        let ids: HashSet<_> = commits.iter().map(|commit| commit.id.as_str()).collect();
        self.by_commit.retain(|id, _| ids.contains(id.as_str()));
        self.errors.retain(|id, _| ids.contains(id.as_str()));
        self.reset_issue_dismissal();
        if self.pushed.as_deref().is_some_and(|id| !ids.contains(id)) {
            self.pushed = None;
        }
    }

    fn defer<'a>(&mut self, commits: impl Iterator<Item = &'a CiCommit>, retry_at: i64) {
        for commit in commits {
            let failure = self.errors.entry(commit.id.clone()).or_default();
            failure.retry_at = retry_at;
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
            return true;
        }
        if let Some(at) = self.poll_at(&commit.id, now) {
            return force || now >= at;
        }
        let Some(cached) = cache.get(&commit.id, commit.is_head, now) else { return true };
        self.apply(query, commit, Ok(cached.summary), now);
        force
    }

    pub(super) fn issue(&self) -> Option<&str> {
        self.current_issue().filter(|issue| Some(*issue) != self.dismissed_issue.as_deref())
    }

    pub(super) fn dismiss_issue(&mut self) {
        self.dismissed_issue = self.current_issue().map(str::to_owned);
    }

    fn current_issue(&self) -> Option<&str> {
        self.setup_error.as_deref().or_else(|| {
            self.errors
                .values()
                .find(|error| error.attempts >= 3)
                .map(|error| error.message.as_str())
        })
    }

    fn reset_issue_dismissal(&mut self) {
        if self.dismissed_issue.is_some() && self.current_issue() != self.dismissed_issue.as_deref()
        {
            self.dismissed_issue = None;
        }
    }

    fn apply(
        &mut self,
        query: &CiQuery,
        commit: &CiCommit,
        result: anyhow::Result<Option<CiSummary>>,
        now: i64,
    ) -> bool {
        let badge = if commit.expires_at.is_some_and(|end| now >= end) {
            Ok(None)
        } else {
            result.map(|summary| {
                summary.map(|summary| CiBadge {
                    summary,
                    url: query.checks_url(&commit.id),
                    expires_at: commit.expires_at,
                    poll: None,
                })
            })
        };
        let changed = self.record(&commit.id, badge, now);
        if self.pushed.as_ref() == Some(&commit.id) {
            self.pushed = None;
        }
        changed
    }

    fn record(&mut self, id: &str, result: anyhow::Result<Option<CiBadge>>, now: i64) -> bool {
        if let Some(badge) = self.by_commit.get_mut(id) {
            badge.poll = badge.poll.and_then(|poll| poll.advance(now));
        }
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                let failure = CiFailure::next(self.errors.get(id), &error, now);
                self.errors.insert(id.to_owned(), failure);
                return true;
            }
        };
        let recovered = self.errors.remove(id).is_some();
        if recovered {
            self.reset_issue_dismissal();
        }
        let Some(mut badge) = result else {
            return self.by_commit.remove(id).is_some() || recovered;
        };
        let previous = self.by_commit.get(id);
        badge.poll = if badge.summary.pending {
            Some(CiPoll::pending(now))
        } else if self.pushed.as_deref() == Some(id)
            || previous.is_some_and(|badge| badge.summary.pending)
        {
            // Providers such as Codecov can publish checks after the workflow has finished.
            CiPoll::recheck(now, CI_RECHECK_DELAYS)
        } else {
            previous.and_then(|badge| badge.poll)
        };
        if previous == Some(&badge) {
            return recovered;
        }
        self.by_commit.insert(id.to_owned(), badge);
        true
    }

    fn expire(&mut self, commits: &[CiCommit], now: i64) -> (Option<i64>, bool) {
        let mut changed = false;
        let mut next = None;
        for commit in commits {
            let Some(end) = commit.expires_at else { continue };
            if end <= now {
                changed |= self.by_commit.remove(&commit.id).is_some();
                changed |= self.errors.remove(&commit.id).is_some();
            } else {
                next = Some(next.map_or(end, |at: i64| at.min(end)));
            }
        }
        (next, changed)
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
        if pushed.is_some() {
            tab.ci.pushed = pushed;
        }
        let cache_path =
            self.session_path.as_ref().map(|path| path.with_file_name("ci-checks-cache.json"));
        self.ci_job = refresh::start(tab, cache_path, force, cx);
    }
}

// Keep history order within each group: pushed, visible, then the remaining commits.
fn prioritize<'a>(
    commits: &mut [&CiCommit],
    pushed: Option<&str>,
    visible: impl Iterator<Item = &'a str>,
) {
    let order: HashMap<_, _> = visible.enumerate().map(|(i, id)| (id, i)).collect();
    commits.sort_by_key(|commit| {
        let id = commit.id.as_str();
        (Some(id) != pushed, order.get(id).copied().unwrap_or(usize::MAX))
    });
}

#[cfg(test)]
#[path = "../../tests/workspace/ci.rs"]
mod tests;
