use std::{collections::HashMap, path::PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

mod cache;
pub use cache::CiCache;

use super::{GitHubTarget, gh_output, gh_path};
use crate::{
    git::{Repository, history::read::HISTORY_LIMIT, text},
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

pub struct CiQuery {
    gh: PathBuf,
    target: CiTarget,
    commits: Vec<CiCommit>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CiTarget {
    url: String,
    branch: String,
}

pub struct CiCommit {
    pub id: String,
    pub expires_at: Option<i64>,
}

impl CiQuery {
    pub fn prepare(repo: &Repository, scope: CiScope, now: i64) -> Result<Option<Self>> {
        Self::prepare_with_gh(repo, scope, now, gh_path)
    }

    pub(in crate::git) fn prepare_with_gh(
        repo: &Repository,
        scope: CiScope,
        now: i64,
        find_gh: impl FnOnce() -> Result<PathBuf>,
    ) -> Result<Option<Self>> {
        if scope == CiScope::Off || !has_workflows(repo)? || !repo.has_head()? {
            return Ok(None);
        }
        let Some(target) = ci_target(repo)? else { return Ok(None) };
        let commits = branch_commits(repo, scope, now)?;
        if commits.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self { gh: find_gh()?, target, commits }))
    }

    pub fn target(&self) -> &CiTarget {
        &self.target
    }

    pub fn commits(&self) -> &[CiCommit] {
        &self.commits
    }

    pub fn summary(&self, id: &str) -> Result<Option<CiSummary>> {
        let slug = self.target.url.trim_start_matches("https://github.com/");
        let json = gh_output(
            &self.gh,
            [
                "api",
                "--method",
                "GET",
                "--paginate",
                "--slurp",
                &format!("repos/{slug}/actions/runs"),
                "-f",
                &format!("head_sha={id}"),
                "-f",
                &format!("branch={}", self.target.branch),
                "-f",
                "per_page=100",
            ],
        )?;
        summarize(&json)
    }

    pub fn checks_url(&self, id: &str) -> String {
        format!("{}/commit/{id}/checks", self.target.url)
    }
}

fn ci_target(repo: &Repository) -> Result<Option<CiTarget>> {
    let Some(local) = repo.current_branch()? else { return Ok(None) };
    let targets = repo.remote_targets()?;
    let (url, branch) = match targets.upstream_branch() {
        Some((remote, branch)) => (repo.github_remote(remote, true)?, branch.to_owned()),
        None => match repo.github_target()? {
            GitHubTarget::Open(url) => (Some(url), local),
            _ => return Ok(None),
        },
    };
    Ok(url.map(|url| CiTarget { url, branch }))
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

fn branch_commits(repo: &Repository, scope: CiScope, now: i64) -> Result<Vec<CiCommit>> {
    let (limit, days) = match scope {
        CiScope::Off => return Ok(Vec::new()),
        CiScope::Hours24 => (HISTORY_LIMIT, 1),
        CiScope::Days3 => (HISTORY_LIMIT, 3),
        CiScope::Days7 => (HISTORY_LIMIT, 7),
        CiScope::Commits5 => ("-5", 0),
        CiScope::Commits10 => ("-10", 0),
        CiScope::Commits20 => ("-20", 0),
    };
    let log = text(&repo.run(["rev-list", limit, "--topo-order", "--timestamp", "HEAD", "--"])?);
    Ok(log
        .lines()
        .filter_map(|line| {
            let (timestamp, id) = line.split_once(' ')?;
            let timestamp = timestamp.parse::<i64>().ok()?;
            let expires_at = (days != 0).then(|| timestamp.saturating_add(days * 86_400 + 1));
            expires_at
                .is_none_or(|expires| (timestamp..expires).contains(&now))
                .then(|| CiCommit { id: id.to_owned(), expires_at })
        })
        .collect())
}

#[derive(Deserialize)]
struct RunPage {
    workflow_runs: Vec<Run>,
}

#[derive(Deserialize)]
struct Run {
    workflow_id: u64,
    event: String,
    run_number: u64,
    run_attempt: u64,
    status: String,
    conclusion: Option<String>,
}

impl Run {
    fn result(&self) -> CiStatus {
        if self.status != "completed" {
            return CiStatus::Pending;
        }
        match self.conclusion.as_deref() {
            Some("success") => CiStatus::Passed,
            Some("failure" | "timed_out" | "startup_failure" | "action_required") => {
                CiStatus::Failed
            }
            _ => CiStatus::Skipped,
        }
    }
}

fn summarize(json: &str) -> Result<Option<CiSummary>> {
    let pages: Vec<RunPage> = serde_json::from_str(json)?;
    let mut latest = HashMap::new();
    for run in pages.iter().flat_map(|page| &page.workflow_runs) {
        let current = latest.entry((run.workflow_id, run.event.as_str())).or_insert(run);
        if (run.run_number, run.run_attempt) > (current.run_number, current.run_attempt) {
            *current = run;
        }
    }
    let mut summary =
        CiSummary { status: CiStatus::Skipped, pending: false, passed: 0, total: latest.len() };
    for status in latest.into_values().map(Run::result) {
        summary.status = summary.status.max(status);
        summary.pending |= status == CiStatus::Pending;
        summary.passed += usize::from(status == CiStatus::Passed);
    }
    Ok((summary.total > 0).then_some(summary))
}

#[cfg(test)]
#[path = "../../../tests/github_actions/rules.rs"]
mod tests;
