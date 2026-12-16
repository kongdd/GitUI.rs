use std::{fs, path::Path, process::Command};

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
    let older_ages = (8..=22).rev().map(|days| days * 86_400);
    for age in older_ages.chain([4 * 86_400, 3 * 86_400, 2 * 86_400, 86_401, 86_400, 60]) {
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
    let snapshot = branch_commits(&repo, CiScope::Commits5, now, &ids[1]).unwrap();
    assert_eq!(snapshot[0].id, ids[1]);
    assert!(snapshot[0].is_head);
    for (scope, count) in [
        (CiScope::Off, 0),
        (CiScope::Hours24, 2),
        (CiScope::Days3, 5),
        (CiScope::Days7, 6),
        (CiScope::Commits5, 5),
        (CiScope::Commits10, 10),
        (CiScope::default(), 20),
    ] {
        let commits = branch_commits(&repo, scope, now, "HEAD").unwrap();
        for commit in &commits {
            assert_eq!(commit.is_head, commit.id == ids[0]);
        }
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
    let sync = repo.sync_targets().unwrap();
    let target = ci_target(&repo, "main", &sync).unwrap().unwrap();
    assert_eq!(target.url, "https://github.com/upstream/app");

    git(path, None, &["remote", "set-url", "--push", "origin", "git@github.com:fork/app.git"]);
    let target = ci_target(&repo, "main", &sync).unwrap().unwrap();
    assert_eq!(target.url, "https://github.com/fork/app");
    assert_eq!(target.branch, "release");
    assert_eq!(
        repo.github_target().unwrap(),
        GitHubTarget::Open("https://github.com/upstream/app".into()),
    );
}
