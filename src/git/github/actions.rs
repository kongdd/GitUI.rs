use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

mod cache;
mod checks;
#[cfg(target_os = "macos")]
pub mod relay;
mod rest;
pub use cache::{CiCache, CiCacheFile};
pub use rest::CheckAccessError;

use super::{Gh, GitHubTarget};
use crate::{
    git::{Repository, SyncTargets, history::read::HISTORY_LIMIT, text},
    settings::CiScope,
};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CiStatus {
    Skipped,
    Passed,
    Pending,
    Failed,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct CiSummary {
    pub status: CiStatus,
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub passed: usize,
    #[serde(default)]
    pub total: usize,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub enum CiChecks {
    Missing,
    Empty,
    Runs(CiSummary),
}

impl CiChecks {
    pub fn summary(self) -> Option<CiSummary> {
        match self {
            Self::Runs(summary) => Some(summary),
            Self::Missing | Self::Empty => None,
        }
    }
}

pub struct CiQuery {
    gh: Gh,
    target: CiTarget,
    commits: Vec<CiCommit>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CiTarget {
    host: Option<String>,
    url: String,
    branch: String,
}

pub struct CiCommit {
    pub id: String,
    pub is_head: bool,
    pub expires_at: Option<i64>,
}

impl CiQuery {
    pub fn prepare(repo: &Repository, scope: CiScope, now: i64) -> Result<Option<Self>> {
        if scope == CiScope::Off || !repo.has_head()? {
            return Ok(None);
        }
        let Some(branch) = repo.current_branch()? else { return Ok(None) };
        Self::prepare_at(repo, scope, now, &branch, &repo.sync_targets()?, "HEAD")
    }

    pub fn prepare_at(
        repo: &Repository,
        scope: CiScope,
        now: i64,
        branch: &str,
        sync: &SyncTargets,
        head: &str,
    ) -> Result<Option<Self>> {
        if scope == CiScope::Off || sync.remotes().is_empty() || !has_workflows(repo)? {
            return Ok(None);
        }
        let Some(target) = ci_target(repo, branch, sync)? else { return Ok(None) };
        let commits = branch_commits(repo, scope, now, head)?;
        if commits.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self { gh: Gh::for_repo(repo)?, target, commits }))
    }

    pub fn target(&self) -> &CiTarget {
        &self.target
    }

    pub fn commits(&self) -> &[CiCommit] {
        &self.commits
    }

    pub fn checks(&self, id: &str) -> Result<CiChecks> {
        match checks::summary(&self.gh, &self.target.url, id) {
            Err(error) if rest::auth_failure(&error) && let Gh::Remote(ssh) = &self.gh => {
                rest::checks(ssh, self.target.slug(), id).map_err(|fallback| {
                    let reason = fallback.to_string();
                    fallback.context(format!("GitHub Actions on {}: {reason}", self.gh.host()))
                })
            }
            result => result.with_context(|| format!(
                "GitHub Actions unavailable on {}. Check the connection and run `gh auth status` there.",
                self.gh.host()
            )),
        }
    }

    pub fn checks_url(&self, id: &str) -> String {
        format!("{}/commit/{id}/checks", self.target.url)
    }
}

impl CiTarget {
    fn slug(&self) -> &str {
        self.url.trim_start_matches("https://github.com/")
    }

    pub fn request_desktop(&self, repo: &Repository) -> Result<()> {
        let ssh = repo.ssh.as_ref().context("Not an SSH repository")?;
        match ssh.check_fallback(self.slug(), "", "approve")?.as_str() {
            "approved" => Ok(()),
            "denied" => anyhow::bail!("Desktop access was declined or timed out."),
            _ => anyhow::bail!("Open the latest GitUI on {} and try again.", ssh.host),
        }
    }
}

fn ci_target(repo: &Repository, local: &str, targets: &SyncTargets) -> Result<Option<CiTarget>> {
    let (url, branch) = match targets.upstream_branch() {
        Some((remote, branch)) => (repo.github_remote(remote, true)?, branch.to_owned()),
        None => match repo.github_target_from(targets.remotes())? {
            GitHubTarget::Open(url) => (Some(url), local.to_owned()),
            _ => return Ok(None),
        },
    };
    let host = repo.ssh_host().map(ToString::to_string);
    Ok(url.map(|url| CiTarget { host, url, branch }))
}

fn has_workflows(repo: &Repository) -> Result<bool> {
    if let Some(ssh) = &repo.ssh {
        return ssh.has_workflows(repo.root());
    }
    Ok(repo.root().join(".github/workflows").read_dir().is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry.file_type().is_ok_and(|kind| kind.is_file())
                && matches!(
                    entry.path().extension().and_then(|ext| ext.to_str()),
                    Some("yml" | "yaml")
                )
        })
    }))
}

fn branch_commits(
    repo: &Repository,
    scope: CiScope,
    now: i64,
    head: &str,
) -> Result<Vec<CiCommit>> {
    let (limit, days) = match scope {
        CiScope::Off => return Ok(Vec::new()),
        CiScope::Hours24 => (HISTORY_LIMIT, 1),
        CiScope::Days3 => (HISTORY_LIMIT, 3),
        CiScope::Days7 => (HISTORY_LIMIT, 7),
        CiScope::Commits5 => (5, 0),
        CiScope::Commits10 => (10, 0),
        CiScope::Commits20 => (20, 0),
    };
    let limit = format!("--max-count={limit}");
    let log = text(&repo.run(["rev-list", &limit, "--topo-order", "--timestamp", head, "--"])?);
    Ok(log
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let (timestamp, id) = line.split_once(' ')?;
            let timestamp = timestamp.parse::<i64>().ok()?;
            let expires_at = (days != 0).then(|| timestamp.saturating_add(days * 86_400 + 1));
            expires_at.is_none_or(|expires| (timestamp..expires).contains(&now)).then(|| CiCommit {
                id: id.to_owned(),
                is_head: index == 0,
                expires_at,
            })
        })
        .collect())
}

#[cfg(test)]
#[path = "../../../tests/github_actions/rules.rs"]
mod tests;
