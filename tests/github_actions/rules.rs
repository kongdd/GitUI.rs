use std::{fs, path::Path, process::Command};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;

use serde_json::{Value, json};
use tempfile::tempdir;

use super::*;

fn git(path: &Path, date: Option<i64>, args: &[&str]) -> String {
    let mut command = Command::new("git");
    command.current_dir(path).args(args);
    if let Some(date) = date {
        command.env("GIT_COMMITTER_DATE", format!("@{date} +0000"));
        command.env("GIT_AUTHOR_DATE", "@1600000000 +0000");
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim_end().to_owned()
}

#[test]
fn selects_current_branch_commits_by_committer_date_or_count() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    git(path, None, &["init", "-b", "main"]);
    let now = 1_760_000_000;
    let mut ids = Vec::new();
    for age in [4 * 86_400, 3 * 86_400, 2 * 86_400, 86_401, 86_400, 60] {
        git(
            path,
            Some(now - age),
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "--allow-empty",
                "--no-gpg-sign",
                "-m",
                "test",
            ],
        );
        ids.push(git(path, None, &["rev-parse", "HEAD"]));
    }
    git(path, None, &["switch", "-c", "other"]);
    git(
        path,
        Some(now),
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "--no-gpg-sign",
            "-m",
            "not on main",
        ],
    );
    git(path, None, &["switch", "main"]);
    ids.reverse();
    let repo = Repository::open(path).unwrap();
    for (scope, count) in [
        (CiScope::Off, 0),
        (CiScope::Hours24, 2),
        (CiScope::Days3, 5),
        (CiScope::Days7, 6),
        (CiScope::Commits5, 5),
        (CiScope::Commits10, 6),
    ] {
        let commits = branch_commits(&repo, scope, now).unwrap();
        assert_eq!(
            commits.into_iter().map(|commit| commit.id).collect::<Vec<_>>(),
            ids[..count],
            "{scope:?}"
        );
    }
}

#[test]
fn requires_a_workflow_file_not_just_a_github_directory() {
    let dir = tempdir().unwrap();
    git(dir.path(), None, &["init"]);
    let repo = Repository::open(dir.path()).unwrap();
    let workflows = dir.path().join(".github/workflows");
    fs::create_dir_all(&workflows).unwrap();
    fs::write(workflows.join("README.md"), "").unwrap();
    fs::create_dir(workflows.join("not-a-file.yml")).unwrap();
    assert!(!has_workflows(&repo).unwrap());
    fs::write(workflows.join("ci.yaml"), "").unwrap();
    assert!(has_workflows(&repo).unwrap());
}

fn run(workflow: u64, number: u64, attempt: u64, status: &str, conclusion: Option<&str>) -> Value {
    json!({
        "workflow_id": workflow, "event": "push", "run_number": number,
        "run_attempt": attempt, "status": status, "conclusion": conclusion,
    })
}

#[test]
fn summarizes_latest_attempt_per_workflow_across_pages() {
    let success = run(1, 5, 2, "completed", Some("success"));
    let old_failure = run(1, 5, 1, "completed", Some("failure"));
    let pending = run(2, 8, 1, "queued", None);
    let failure = run(3, 2, 1, "completed", Some("timed_out"));
    let skipped = run(4, 2, 1, "completed", Some("skipped"));
    for (runs, status, pending, passed, total) in [
        (vec![], None, false, 0, 0),
        (vec![skipped.clone()], Some(CiStatus::Skipped), false, 0, 1),
        (vec![success.clone(), old_failure.clone(), skipped], Some(CiStatus::Passed), false, 1, 2),
        (vec![old_failure, pending.clone(), success.clone()], Some(CiStatus::Pending), true, 1, 2),
        (vec![success.clone(), failure.clone(), pending], Some(CiStatus::Failed), true, 1, 3),
        (vec![success, failure], Some(CiStatus::Failed), false, 1, 2),
    ] {
        let pages: Vec<_> = runs.into_iter().map(|run| json!({"workflow_runs": [run]})).collect();
        let expected = status.map(|status| CiSummary { status, pending, passed, total });
        assert_eq!(summarize(&json!(pages).to_string()).unwrap(), expected);
    }
}

#[test]
fn tracked_branch_queries_the_github_push_target_not_the_fetch_target() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    git(path, None, &["init", "-b", "main"]);
    git(
        path,
        None,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "--no-gpg-sign",
            "-m",
            "test",
        ],
    );
    git(path, None, &["remote", "add", "origin", "git@github.com:upstream/app.git"]);
    git(path, None, &["config", "branch.main.remote", "origin"]);
    git(path, None, &["config", "branch.main.merge", "refs/heads/release"]);
    let repo = Repository::open(path).unwrap();
    assert_eq!(ci_target(&repo).unwrap().unwrap().url, "https://github.com/upstream/app");

    git(path, None, &["remote", "set-url", "--push", "origin", "git@github.com:fork/app.git"]);
    let target = ci_target(&repo).unwrap().unwrap();
    assert_eq!(target.url, "https://github.com/fork/app");
    assert_eq!(target.branch, "release");
    assert_eq!(
        repo.github_target().unwrap(),
        GitHubTarget::Open("https://github.com/upstream/app".into()),
    );
}

#[test]
#[cfg(unix)]
fn queries_exact_commit_and_tracking_branch_without_shell_interpretation() {
    let dir = tempdir().unwrap();
    let gh = dir.path().join("fake gh");
    fs::write(&gh, r#"#!/bin/sh
set -eu
[ "$GH_HOST" = github.com ]
[ "$*" = 'api --method GET --paginate --slurp repos/owner/repo/actions/runs -f head_sha=abc -f branch=release/a&b -f per_page=100' ]
printf '%s' '[{"workflow_runs":[]}]'
"#).unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    let query = CiQuery {
        gh,
        target: CiTarget {
            url: "https://github.com/owner/repo".into(),
            branch: "release/a&b".into(),
        },
        commits: Vec::new(),
    };
    assert_eq!(query.summary("abc").unwrap(), None);
    assert_eq!(query.checks_url("abc"), "https://github.com/owner/repo/commit/abc/checks");
}
