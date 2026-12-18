//! Read public checks on the repository host without using the client's credentials.
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use super::{
    CiChecks, CiStatus, CiSummary,
    checks::{check_result, record},
};
use crate::git::ssh::Connection;

#[derive(Debug)]
pub struct CheckAccessError {
    desktop: bool,
    retry_at: Option<i64>,
    reason: &'static str,
}

impl CheckAccessError {
    pub fn reset_at(error: &anyhow::Error) -> Option<i64> {
        error.downcast_ref::<Self>()?.retry_at
    }
}

impl std::fmt::Display for CheckAccessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let action = if self.desktop {
            "Open the latest GitUI on the Mac and check desktop `gh auth status`."
        } else {
            "Check `gh auth status` in the SSH session."
        };
        write!(f, "{} {action}", self.reason)
    }
}

impl std::error::Error for CheckAccessError {}

pub(super) fn auth_failure(error: &anyhow::Error) -> bool {
    let detail = error.to_string().to_ascii_lowercase();
    [
        "http 401",
        "http 403",
        "gh auth login",
        "bad credentials",
        "gh: not found",
        "gh: command not found",
    ]
    .iter()
    .any(|reason| detail.contains(reason))
}

pub(super) fn checks(ssh: &Connection, slug: &str, oid: &str) -> Result<CiChecks> {
    ensure!(oid.len() == 40 && oid.bytes().all(|b| b.is_ascii_hexdigit()), "Invalid commit ID");
    let result = read_pages(|page| ssh.check_fallback(slug, oid, page));
    if let Err(error) = &result
        && let Some(at) = CheckAccessError::reset_at(error)
    {
        ssh.anonymous_reset.fetch_max(at, std::sync::atomic::Ordering::Relaxed);
    }
    result
}

fn unavailable(system: &str, response: &str) -> anyhow::Error {
    let (code, reset) = response.split_once(' ').unwrap_or((response, ""));
    let retry_at = matches!(code, "403" | "429").then(|| {
        let now = chrono::Utc::now().timestamp();
        reset.parse().ok().filter(|at| (now + 1..=now + 3600).contains(at)).unwrap_or(now + 60)
    });
    let reason = match code {
        "403" | "429" => "Anonymous GitHub API quota exhausted or access denied.",
        "404" => "Anonymous access unavailable. Check the repository and commit.",
        "relay" => "The Mac could not read GitHub checks.",
        "no-curl" => "Install curl on the SSH host to read public checks.",
        "network" => "Cannot reach the GitHub API from the SSH host.",
        _ => "GitHub could not return public checks.",
    };
    CheckAccessError {
        reason,
        desktop: system == "Darwin"
            && matches!(code, "401" | "403" | "404" | "429" | "no-curl" | "relay"),
        retry_at,
    }
    .into()
}

#[derive(Deserialize)]
struct Runs {
    total_count: usize,
    check_runs: Vec<Run>,
}

#[derive(Deserialize)]
struct Run {
    status: String,
    conclusion: Option<String>,
}

#[derive(Deserialize)]
struct Statuses {
    total_count: usize,
    statuses: Vec<Status>,
}

#[derive(Deserialize)]
struct Status {
    state: String,
}

fn read_pages(mut fetch: impl FnMut(usize) -> Result<String>) -> Result<CiChecks> {
    let mut summary = CiSummary { status: CiStatus::Skipped, pending: false, passed: 0, total: 0 };
    for page in 1..=10 {
        let body = fetch(page)?;
        if let Some(error) = body.strip_prefix("error ") {
            let (system, code) = error.split_once(' ').context("Invalid GitHub response")?;
            return Err(unavailable(system, code));
        }
        if page == 1
            && let Some(reply) = body.strip_prefix("gitui-ci:")
        {
            return Ok(serde_json::from_str(reply)?);
        }
        // REST defaults to the latest check runs and the latest status per context.
        let mut json = serde_json::Deserializer::from_str(&body);
        let runs = Runs::deserialize(&mut json)?;
        let statuses = Statuses::deserialize(&mut json)?;
        json.end()?;
        for run in runs.check_runs {
            let result = if run.status == "completed" {
                check_result(&run.conclusion.unwrap_or_default().to_ascii_uppercase())
            } else {
                CiStatus::Pending
            };
            record(&mut summary, result);
        }
        for status in statuses.statuses {
            record(&mut summary, check_result(&status.state.to_ascii_uppercase()));
        }
        if page * 100 >= runs.total_count.max(statuses.total_count) {
            ensure!(
                Some(summary.total) == runs.total_count.checked_add(statuses.total_count),
                "Incomplete GitHub checks"
            );
            return Ok(if summary.total == 0 { CiChecks::Empty } else { CiChecks::Runs(summary) });
        }
    }
    bail!("Too many GitHub checks for anonymous access")
}

#[cfg(test)]
#[path = "../../../../tests/github_actions/rest.rs"]
mod tests;
