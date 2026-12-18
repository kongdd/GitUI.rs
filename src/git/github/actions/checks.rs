use std::{collections::HashMap, time::Duration};

use anyhow::{Context, Result};
use serde::Deserialize;

use super::{CiChecks, CiStatus, CiSummary, Gh};

const QUERY: &str = r#"
query($owner: String!, $name: String!, $oid: GitObjectID!, $endCursor: String) {
  repository(owner: $owner, name: $name) {
    object(oid: $oid) {
      ... on Commit {
        statusCheckRollup {
          contexts(first: 100, after: $endCursor) {
            pageInfo { hasNextPage endCursor }
            nodes {
              __typename
              ... on CheckRun {
                databaseId name status conclusion
                checkSuite { app { id } workflowRun { event workflow { id } } }
              }
              ... on StatusContext { state }
            }
          }
        }
      }
    }
  }
}
"#;

pub(super) fn summary(
    gh: &Gh,
    url: &str,
    oid: &str,
    timeout: Option<Duration>,
) -> Result<CiChecks> {
    let (owner, name) = url
        .strip_prefix("https://github.com/")
        .and_then(|slug| slug.split_once('/'))
        .context("Invalid GitHub repository URL")?;
    let json = gh.run(
        [
            "api",
            "graphql",
            "--paginate",
            "-f",
            &format!("query={QUERY}"),
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("name={name}"),
            "-f",
            &format!("oid={oid}"),
        ],
        timeout,
    )?;
    summarize(&json)
}

#[derive(Deserialize)]
struct Page {
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    repository: RepositoryNode,
}

#[derive(Deserialize)]
struct RepositoryNode {
    object: Option<Commit>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    status_check_rollup: Option<Rollup>,
}

#[derive(Deserialize)]
struct Rollup {
    contexts: Contexts,
}

#[derive(Deserialize)]
struct Contexts {
    nodes: Vec<Check>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename", rename_all_fields = "camelCase")]
enum Check {
    CheckRun {
        database_id: u64,
        name: String,
        status: String,
        conclusion: Option<String>,
        check_suite: Option<CheckSuite>,
    },
    StatusContext {
        state: String,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckSuite {
    app: Option<NodeId>,
    workflow_run: Option<WorkflowRun>,
}

#[derive(Deserialize)]
struct WorkflowRun {
    event: String,
    workflow: Option<NodeId>,
}

#[derive(Deserialize)]
struct NodeId {
    id: String,
}

impl CheckSuite {
    fn workflow_key(&self) -> Option<(&str, Option<&str>)> {
        let run = self.workflow_run.as_ref()?;
        Some((&run.event, run.workflow.as_ref().map(|workflow| workflow.id.as_str())))
    }
}

fn summarize(json: &str) -> Result<CiChecks> {
    // gh --paginate emits consecutive JSON objects. Older gh versions lack --slurp.
    let pages = serde_json::Deserializer::from_str(json)
        .into_iter::<Page>()
        .collect::<serde_json::Result<Vec<_>>>()?;
    anyhow::ensure!(!pages.is_empty(), "Empty GitHub checks response");
    if pages.iter().any(|page| page.data.repository.object.is_none()) {
        return Ok(CiChecks::Missing);
    }
    let checks = pages
        .iter()
        .filter_map(|page| page.data.repository.object.as_ref()?.status_check_rollup.as_ref())
        .flat_map(|rollup| &rollup.contexts.nodes);
    let mut latest = HashMap::new();
    let mut summary = CiSummary { status: CiStatus::Skipped, pending: false, passed: 0, total: 0 };
    for check in checks {
        match check {
            Check::StatusContext { state } => record(&mut summary, check_result(state)),
            Check::CheckRun { database_id, name, status, conclusion, check_suite } => {
                let suite = check_suite.as_ref();
                let app = suite.and_then(|suite| suite.app.as_ref()).map(|app| &app.id);
                // A commit can have the same job on several branches or attempts.
                let key = (app, suite.and_then(CheckSuite::workflow_key), name);
                let result = if status == "COMPLETED" {
                    check_result(conclusion.as_deref().unwrap_or_default())
                } else {
                    CiStatus::Pending
                };
                let current = latest.entry(key).or_insert((*database_id, result));
                if *database_id > current.0 {
                    *current = (*database_id, result);
                }
            }
        }
    }
    for (_, result) in latest.into_values() {
        record(&mut summary, result);
    }
    Ok(if summary.total > 0 { CiChecks::Runs(summary) } else { CiChecks::Empty })
}

pub(super) fn check_result(state: &str) -> CiStatus {
    match state {
        "SUCCESS" => CiStatus::Passed,
        "EXPECTED" | "PENDING" => CiStatus::Pending,
        "FAILURE" | "ERROR" | "TIMED_OUT" | "STARTUP_FAILURE" | "ACTION_REQUIRED" => {
            CiStatus::Failed
        }
        _ => CiStatus::Skipped,
    }
}

pub(super) fn record(summary: &mut CiSummary, status: CiStatus) {
    summary.status = summary.status.max(status);
    summary.pending |= status == CiStatus::Pending;
    summary.passed += usize::from(status == CiStatus::Passed);
    summary.total += 1;
}

#[cfg(test)]
#[path = "../../../../tests/github_actions/checks.rs"]
mod tests;
