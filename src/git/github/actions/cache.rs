use std::{collections::BTreeMap, path::Path, sync::Mutex};

use serde::{Deserialize, Serialize};

use super::{CiChecks, CiStatus, CiSummary, CiTarget};
use crate::storage;

const EMPTY_HEAD_TTL: i64 = 120;
static WRITER: Mutex<()> = Mutex::new(());

// GitHub checks are queried by repository and commit, not branch.
#[derive(Default, Deserialize, Serialize)]
#[serde(transparent)]
pub struct CiCacheFile(BTreeMap<String, CiCache>);

impl CiCacheFile {
    pub fn load(path: &Path) -> Self {
        storage::load(path).unwrap_or_default()
    }

    pub fn take(mut self, target: &CiTarget) -> CiCache {
        self.0.remove(&target.cache_key()).unwrap_or_default()
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(transparent)]
pub struct CiCache(BTreeMap<String, CachedStatus>);

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct CachedStatus {
    pub summary: Option<CiSummary>,
    checked_at: i64,
    // Older empty entries also included commits absent from GitHub.
    #[serde(default)]
    confirmed_empty: bool,
}

impl CachedStatus {
    fn is_valid(&self) -> bool {
        self.summary.map_or(self.confirmed_empty, |s| {
            s.total > 0 && !s.pending && s.status != CiStatus::Pending
        })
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
    pub fn get(&self, id: &str, is_head: bool, now: i64) -> Option<CachedStatus> {
        let entry = self.0.get(id)?;
        if !entry.is_valid() {
            return None;
        }
        // A newly pushed HEAD can appear before GitHub schedules its checks.
        let age = now.saturating_sub(entry.checked_at);
        (!is_head || entry.summary.is_some() || (0..EMPTY_HEAD_TTL).contains(&age))
            .then_some(*entry)
    }

    pub fn update(
        path: &Path,
        target: &CiTarget,
        results: Vec<(String, CiChecks)>,
        now: i64,
    ) -> anyhow::Result<()> {
        let _guard = WRITER.lock().unwrap_or_else(|error| error.into_inner());
        let mut file = CiCacheFile::load(path).0;
        let cache = file.entry(target.cache_key()).or_default();
        let mut changed = false;
        for (id, checks) in results {
            let entry = CachedStatus {
                summary: checks.summary(),
                checked_at: now,
                confirmed_empty: checks == CiChecks::Empty,
            };
            if entry.is_valid() {
                cache.0.insert(id, entry);
                changed = true;
            } else {
                changed |= cache.0.remove(&id).is_some();
            }
        }
        if changed {
            file.retain(|_, cache| !cache.0.is_empty());
            storage::save(path, &file)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../../tests/github_actions/cache.rs"]
mod tests;
