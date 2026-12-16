use std::{path::Path, process::Command};

#[cfg(unix)]
use std::{fs, os::unix::fs::PermissionsExt as _};

use gitui_rs::git::{
    Repository,
    github::{GitHub, GitHubTarget, Visibility},
};
use tempfile::tempdir;

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git").current_dir(path).args(args).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn init(path: &Path) -> Repository {
    git(path, &["init", "-b", "main"]);
    Repository::open(path).unwrap()
}

#[cfg(unix)]
fn account(dir: &Path) -> GitHub {
    let gh = dir.join("fake gh");
    fs::write(
        &gh,
        r#"#!/bin/sh
set -eu
[ "$GH_HOST" = github.com ] && [ "$GH_PROMPT_DISABLED" = 1 ] || exit 1
case "$*" in
    'api user --jq .login') echo alice ;;
    'repo create alice/private --private'|'repo create alice/public --public')
        printf '%s\n' "$*" >> "$(dirname "$0")/creates" ;;
    *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    GitHub::authenticate(gh).unwrap()
}

// GITUI_TEST_SSH_REPO=ssh://host/absolute/path cargo test --test github live_ssh_checks -- --ignored --nocapture
#[test]
#[ignore = "requires an SSH worktree with GitHub checks and authenticated remote gh"]
fn live_ssh_checks() -> anyhow::Result<()> {
    use anyhow::Context;
    use gitui_rs::{
        git::{github::actions::CiQuery, ssh::SshLocation},
        settings::CiScope,
    };

    let location: SshLocation = std::env::var("GITUI_TEST_SSH_REPO")?.parse()?;
    let (repo, _) = location.open_repository()?;
    let query = CiQuery::prepare(&repo, CiScope::Commits5, 0)?
        .context("Expected a GitHub branch with workflows and commits")?;
    for commit in query.commits() {
        if let Some(checks) = query.checks(&commit.id)?.summary() {
            anyhow::ensure!(checks.total > 0 && checks.passed <= checks.total);
            println!("{} {}: {checks:?}", location.hostname(), commit.id);
            return Ok(());
        }
    }
    anyhow::bail!("No GitHub checks found on the latest five commits")
}

#[test]
fn github_target_prefers_origin_and_normalizes_ssh_and_https() {
    let dir = tempdir().unwrap();
    let repo = init(dir.path());
    assert_eq!(repo.github_target().unwrap(), GitHubTarget::Publish);

    git(repo.root(), &["remote", "add", "origin", "https://github.com.example.org/alice/app.git"]);
    assert_eq!(repo.github_target().unwrap(), GitHubTarget::Unavailable);

    git(repo.root(), &["remote", "add", "backup", "ssh://git@ssh.github.com:443/team/app.git"]);
    assert_eq!(
        repo.github_target().unwrap(),
        GitHubTarget::Open("https://github.com/team/app".into())
    );

    for url in ["git@github.com:alice/app.git", "https://github.com/alice/app.git"] {
        git(repo.root(), &["remote", "set-url", "origin", url]);
        assert_eq!(
            repo.github_target().unwrap(),
            GitHubTarget::Open("https://github.com/alice/app".into())
        );
    }
}

#[test]
#[cfg(unix)]
fn publishes_only_committed_changes_and_sets_upstream() {
    let dir = tempdir().unwrap();
    let repo = init(dir.path());
    let github = account(dir.path());
    assert_eq!(github.owner(), "alice");

    let destination = tempdir().unwrap();
    git(destination.path(), &["init", "--bare", "-b", "main"]);
    let url = "https://github.com/alice/private";
    git(
        repo.root(),
        &[
            "config",
            &format!("url.{}.insteadOf", destination.path().display()),
            &format!("{url}.git"),
        ],
    );
    git(
        repo.root(),
        &[
            "-c",
            "user.name=Alice",
            "-c",
            "user.email=alice@example.com",
            "commit",
            "--allow-empty",
            "--no-gpg-sign",
            "-m",
            "First commit",
        ],
    );
    fs::write(repo.root().join("uncommitted"), "not published").unwrap();

    assert_eq!(github.publish(&repo, "private", Visibility::Private).unwrap(), url);
    assert_eq!(git(repo.root(), &["rev-parse", "--abbrev-ref", "@{upstream}"]), "origin/main");
    assert_eq!(
        git(destination.path(), &["rev-parse", "main"]),
        git(repo.root(), &["rev-parse", "main"])
    );
    assert_eq!(git(destination.path(), &["ls-tree", "--name-only", "main"]), "");
    assert_eq!(
        fs::read_to_string(dir.path().join("creates")).unwrap(),
        "repo create alice/private --private\n"
    );
}

#[test]
#[cfg(unix)]
fn publishes_empty_repositories_but_never_replaces_a_remote() {
    let dir = tempdir().unwrap();
    let repo = init(dir.path());
    let github = account(dir.path());
    let log = dir.path().join("creates");
    assert!(github.publish(&repo, "other/project", Visibility::Public).is_err());
    assert!(!log.exists());

    let url = github.publish(&repo, "public", Visibility::Public).unwrap();
    assert_eq!(repo.github_target().unwrap(), GitHubTarget::Open(url));
    assert!(github.publish(&repo, "private", Visibility::Private).is_err());
    assert_eq!(fs::read_to_string(log).unwrap(), "repo create alice/public --public\n");
}
