use serde_json::{Value, json};

use super::*;

fn job(id: u64, name: &str, status: &str, conclusion: Option<&str>) -> Value {
    json!({
        "__typename": "CheckRun", "databaseId": id, "name": name,
        "status": status, "conclusion": conclusion,
        "checkSuite": {"app": {"id": "actions"}, "workflowRun": {
            "event": "push", "workflow": {"id": "ci"}
        }},
    })
}

fn context(state: &str) -> Value {
    json!({"__typename": "StatusContext", "state": state})
}

fn page(nodes: Vec<Value>) -> Value {
    json!({"data": {"repository": {"object": {
        "statusCheckRollup": {"contexts": {"nodes": nodes}}
    }}}})
}

#[test]
fn counts_jobs_and_external_statuses_across_pages_without_counting_old_runs() {
    let macos = job(10, "macOS", "COMPLETED", Some("SUCCESS"));
    let old_windows = job(9, "Windows", "COMPLETED", Some("SUCCESS"));
    for (state, conclusion, status, pending, passed) in [
        ("IN_PROGRESS", None, CiStatus::Pending, true, 3),
        ("COMPLETED", Some("FAILURE"), CiStatus::Failed, false, 3),
        ("COMPLETED", Some("SUCCESS"), CiStatus::Passed, false, 4),
    ] {
        let latest_windows = job(11, "Windows", state, conclusion);
        let first = page(vec![macos.clone(), latest_windows, context("SUCCESS")]);
        let second = page(vec![old_windows.clone(), context("SUCCESS")]);
        assert_eq!(
            summarize(&format!("{first}\n{second}")).unwrap(),
            CiChecks::Runs(CiSummary { status, pending, passed, total: 4 }),
        );
    }
}

#[test]
fn keeps_distinct_workflows_events_and_apps_with_the_same_job_name() {
    let push = job(1, "Test", "COMPLETED", Some("SUCCESS"));
    let mut pull_request = job(2, "Test", "COMPLETED", Some("SUCCESS"));
    pull_request["checkSuite"]["workflowRun"]["event"] = json!("pull_request");
    let mut other_workflow = job(3, "Test", "COMPLETED", Some("SKIPPED"));
    other_workflow["checkSuite"]["workflowRun"]["workflow"]["id"] = json!("other");
    let mut other_app = job(4, "Test", "COMPLETED", Some("SUCCESS"));
    other_app["checkSuite"]["app"]["id"] = json!("external");
    other_app["checkSuite"]["workflowRun"] = Value::Null;
    let checks = page(vec![push, pull_request, other_workflow, other_app]);
    assert_eq!(
        summarize(&checks.to_string()).unwrap(),
        CiChecks::Runs(CiSummary { status: CiStatus::Passed, pending: false, passed: 3, total: 4 }),
    );
}

#[test]
fn external_statuses_can_fail_or_keep_a_commit_pending() {
    let checks = page(vec![context("ERROR"), context("EXPECTED")]);
    assert_eq!(
        summarize(&checks.to_string()).unwrap(),
        CiChecks::Runs(CiSummary { status: CiStatus::Failed, pending: true, passed: 0, total: 2 }),
    );
}

#[test]
fn empty_or_truncated_output_is_not_a_successful_query() {
    assert!(summarize("").is_err());
    assert!(summarize(&format!("{}{{", page(vec![context("SUCCESS")]))).is_err());
}

#[test]
fn distinguishes_missing_commits_from_empty_rollups() {
    let missing = json!({"data": {"repository": {"object": null}}});
    assert_eq!(summarize(&missing.to_string()).unwrap(), CiChecks::Missing);
    for page in
        [json!({"data": {"repository": {"object": {"statusCheckRollup": null}}}}), page(Vec::new())]
    {
        assert_eq!(summarize(&page.to_string()).unwrap(), CiChecks::Empty);
    }
}

#[test]
#[cfg(unix)]
fn queries_the_exact_commit_with_pagination() {
    use std::{fs, os::unix::fs::PermissionsExt as _};

    let dir = tempfile::tempdir().unwrap();
    let gh = dir.path().join("fake gh");
    fs::write(
        &gh,
        r#"#!/bin/sh
set -eu
[ "$GH_HOST" = github.com ]
[ "$1 $2 $3 $4" = 'api graphql --paginate -f' ]
case "$5" in *'statusCheckRollup'*'pageInfo { hasNextPage endCursor }'*) ;; *) exit 1 ;; esac
[ "$7" = owner=owner ]
[ "$9" = name=repo ]
[ "${11}" = oid=abc ]
printf '%s' '{"data":{"repository":{"object":null}}}'
"#,
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        summary(&Gh::Local(gh), "https://github.com/owner/repo", "abc", None).unwrap(),
        CiChecks::Missing
    );
}
