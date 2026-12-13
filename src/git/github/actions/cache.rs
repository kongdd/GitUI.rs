use std::{collections::BTreeMap, path::Path, sync::Mutex};

use serde::{Deserialize, Serialize};

use super::{CiStatus, CiSummary, CiTarget};
use crate::storage;

const DAY: i64 = 24 * 60 * 60;
const RETENTION: i64 = 30 * DAY;
static WRITER: Mutex<()> = Mutex::new(());

type CacheFile = BTreeMap<String, BTreeMap<String, CiCache>>;

#[derive(Default, Deserialize, Serialize)]
#[serde(transparent)]
pub struct CiCache(BTreeMap<String, CachedStatus>);

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct CachedStatus {
    #[serde(flatten)]
    pub summary: CiSummary,
    checked_at: i64,
}

impl CachedStatus {
    pub fn is_fresh(&self, now: i64) -> bool {
        (0..DAY).contains(&now.saturating_sub(self.checked_at))
    }
}

impl CiTarget {
    fn cache_key(&self) -> String {
        match &self.host {
            Some(host) => format!("ssh://{host}/{}", self.url),
            None => self.url.clone(),
        }
    }
}

impl CiCache {
    pub fn load(path: &Path, target: &CiTarget) -> Self {
        let mut file = storage::load::<CacheFile>(path).unwrap_or_default();
        file.get_mut(&target.cache_key())
            .and_then(|branches| branches.remove(&target.branch))
            .unwrap_or_default()
    }

    pub fn get(&self, id: &str, now: i64) -> Option<CachedStatus> {
        self.0.get(id).copied().filter(|entry| {
            entry.summary.total > 0
                && !entry.summary.pending
                && entry.summary.status != CiStatus::Pending
                && now.saturating_sub(entry.checked_at) < RETENTION
        })
    }

    pub fn update(
        path: &Path,
        target: &CiTarget,
        results: Vec<(String, Option<CiSummary>)>,
        now: i64,
    ) -> anyhow::Result<()> {
        let _guard = WRITER.lock().unwrap_or_else(|error| error.into_inner());
        let mut file = storage::load::<CacheFile>(path).unwrap_or_default();
        let cache =
            file.entry(target.cache_key()).or_default().entry(target.branch.clone()).or_default();
        let mut changed = false;
        for (id, summary) in results {
            if let Some(summary) = summary.filter(|s| !s.pending && s.status != CiStatus::Pending) {
                cache.0.insert(id, CachedStatus { summary, checked_at: now });
                changed = true;
            } else {
                changed |= cache.0.remove(&id).is_some();
            }
        }
        if changed {
            prune(&mut file, now);
            storage::save(path, &file)?;
        }
        Ok(())
    }
}

fn prune(file: &mut CacheFile, now: i64) {
    file.retain(|_, branches| {
        branches.retain(|_, cache| {
            cache.0.retain(|_, entry| now.saturating_sub(entry.checked_at) < RETENTION);
            !cache.0.is_empty()
        });
        !branches.is_empty()
    });
}

#[cfg(test)]
#[path = "../../../../tests/github_actions/cache.rs"]
mod tests;
