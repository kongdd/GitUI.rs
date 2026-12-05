use std::{fs, path::Path, process::Command};

use gitui_rs::git::{Area, Change, CommitState, IndexAction, LineStats, Repository, SyncAction};
use tempfile::{TempDir, tempdir};

fn git(path: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(path)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init() -> TempDir {
    let dir = tempdir().unwrap();
    let path = dir.path();
    git(path, &["init", "-b", "main"]);
    git(path, &["config", "user.email", "test@example.com"]);
    git(path, &["config", "user.name", "GitUI Test"]);
    git(path, &["config", "commit.gpgsign", "false"]);
    dir
}

fn find(repo: &Repository, path: &str, area: Area) -> Change {
    repo.status()
        .unwrap()
        .changes
        .into_iter()
        .find(|change| change.file.path == Path::new(path) && change.area == area)
        .unwrap()
}

#[test]
fn stages_and_unstages_literal_paths_before_the_first_commit() {
    let dir = init();
    let repo = Repository::open(dir.path()).unwrap();
    let name = "file*[.]\n.txt";
    fs::write(dir.path().join(name), "first\n").unwrap();
    let status = repo.status().unwrap();
    assert_eq!(status.branch, "main");
    assert!(status.commit_state() == CommitState::Empty);
    assert_eq!(status.changes.len(), 1);

    let untracked = find(&repo, name, Area::Untracked);
    assert!(repo.diff(&untracked).unwrap().contains("+first"));
    assert!(repo.commit("  ").is_err());
    repo.change_index(&untracked).unwrap();

    let staged = find(&repo, name, Area::Staged);
    assert_eq!(staged.action(), Some(IndexAction::Unstage));
    assert!(repo.diff(&staged).unwrap().contains("+first"));
    assert!(repo.status().unwrap().commit_state() == CommitState::Ready);
    repo.change_index(&staged).unwrap();
    assert_eq!(
        find(&repo, name, Area::Untracked).action(),
        Some(IndexAction::Stage)
    );
    assert_eq!(
        fs::read_to_string(dir.path().join(name)).unwrap(),
        "first\n"
    );
}

#[test]
fn separates_index_and_worktree_and_commits_only_staged_changes() {
    let dir = init();
    let path = dir.path().join("note.txt");
    fs::write(&path, "original\n").unwrap();
    let repo = Repository::open(dir.path()).unwrap();
    repo.change_index(&find(&repo, "note.txt", Area::Untracked))
        .unwrap();
    repo.commit("Initial commit").unwrap();
    assert!(repo.status().unwrap().changes.is_empty());

    fs::write(&path, "staged\n").unwrap();
    repo.change_index(&find(&repo, "note.txt", Area::Working))
        .unwrap();
    fs::write(&path, "working\n").unwrap();

    let staged = find(&repo, "note.txt", Area::Staged);
    let working = find(&repo, "note.txt", Area::Working);
    let replacement = Some(LineStats {
        additions: 1,
        deletions: 1,
    });
    assert_eq!(staged.file.stats, replacement);
    assert_eq!(working.file.stats, replacement);
    assert!(repo.diff(&staged).unwrap().contains("-original\n+staged"));
    assert!(repo.diff(&working).unwrap().contains("-staged\n+working"));

    repo.change_index(&staged).unwrap();
    assert_eq!(repo.status().unwrap().changes.len(), 1);
    assert_eq!(fs::read_to_string(&path).unwrap(), "working\n");
    repo.change_index(&find(&repo, "note.txt", Area::Working))
        .unwrap();
    fs::write(&path, "another edit\n").unwrap();
    repo.commit("Follow-up").unwrap();

    let changes = repo.status().unwrap().changes;
    assert_eq!(changes.len(), 1);
    assert!(
        repo.diff(&changes[0])
            .unwrap()
            .contains("-working\n+another edit")
    );
}

#[test]
fn conflicts_are_reported_without_exposing_index_actions() {
    let dir = init();
    let root = dir.path();
    let path = root.join("file.txt");
    fs::write(&path, "base\n").unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    git(root, &["switch", "-c", "side"]);
    fs::write(&path, "side\n").unwrap();
    git(root, &["commit", "-am", "side"]);
    git(root, &["switch", "main"]);
    fs::write(&path, "main\n").unwrap();
    git(root, &["commit", "-am", "main"]);

    let result = Command::new("git")
        .current_dir(root)
        .args(["merge", "side"])
        .output()
        .unwrap();
    assert!(!result.status.success());

    let repo = Repository::open(root).unwrap();
    let status = repo.status().unwrap();
    assert!(status.commit_state() == CommitState::Conflicted);
    assert_eq!(status.changes.len(), 1);
    let file = &status.changes[0];
    assert!(file.area == Area::Conflicted);
    assert!(file.action().is_none());
    assert!(repo.diff(file).is_err());
    assert!(repo.change_index(file).is_err());
}

#[test]
fn browses_recent_commits_and_file_diffs_in_a_clean_repository() {
    let dir = init();
    let repo = Repository::open(dir.path()).unwrap();
    assert!(repo.recent_commits().unwrap().is_empty());

    let path = Path::new("a file.txt");
    fs::write(dir.path().join(path), "one\n").unwrap();
    git(dir.path(), &["add", "--", "a file.txt"]);
    repo.commit("Initial commit").unwrap();
    fs::write(dir.path().join(path), "two\n").unwrap();
    git(dir.path(), &["add", "--", "a file.txt"]);
    repo.commit("Update the file").unwrap();

    let commits = repo.recent_commits().unwrap();
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].subject, "Update the file");
    assert_eq!(commits[0].author, "GitUI Test");
    assert_eq!(commits[0].author_email, "test@example.com");
    assert_eq!(commits[0].parents, [commits[1].id()]);
    assert!(commits[1].parents.is_empty());
    assert_eq!(commits[0].tree_id.len(), commits[0].id().len());
    let locations = repo.locations().unwrap();
    let branch = &locations[0].refs[0];
    assert_eq!(branch.name, "main");
    assert!(branch.points_to(&commits[0]));
    assert!(!branch.points_to(&commits[1]));
    let files = repo.commit_files(&commits[0]).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, path);
    assert_eq!(files[0].code, 'M');
    assert_eq!(
        files[0].stats,
        Some(LineStats {
            additions: 1,
            deletions: 1
        })
    );
    assert!(
        repo.commit_diff(&commits[0], path)
            .unwrap()
            .contains("-one\n+two")
    );
    assert_eq!(commits[1].files[0].path, path);
    assert!(
        repo.commit_diff(&commits[1], path)
            .unwrap()
            .contains("+one")
    );
    assert!(repo.status().unwrap().changes.is_empty());
}

#[test]
fn history_retains_empty_commits_and_counts_deleted_text_and_binary_files() {
    let dir = init();
    let root = dir.path();
    let name = "a\tfile\n.txt";
    fs::write(root.join(name), "one\ntwo\n").unwrap();
    fs::write(root.join("binary"), b"\0\x01").unwrap();
    git(root, &["add", "--", name, "binary"]);
    git(root, &["commit", "-m", "Add files"]);
    git(root, &["branch", "before-delete"]);
    git(root, &["rm", "--", name, "binary"]);
    git(root, &["commit", "-m", "Delete files"]);
    git(
        root,
        &["commit", "--allow-empty", "--allow-empty-message", "-m", ""],
    );
    git(root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(
        root,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );

    let repo = Repository::open(root).unwrap();
    let commits = repo.recent_commits().unwrap();
    assert_eq!(commits.len(), 3);
    assert!(commits[0].subject.is_empty() && commits[0].files.is_empty());
    let files = repo.commit_files(&commits[1]).unwrap();
    assert_eq!(files.len(), 2);
    assert!(files.iter().all(|file| file.code == 'D'));
    assert_eq!(files[0].path, Path::new(name));
    assert_eq!(
        files[0].stats,
        Some(LineStats {
            additions: 0,
            deletions: 2
        })
    );
    assert_eq!(files[1].path, Path::new("binary"));
    assert_eq!(files[1].stats, None);
    let locations = repo.locations().unwrap();
    assert_eq!(locations[1].refs.len(), 1);
    assert_eq!(locations[1].refs[0].name, "origin/main");
    assert!(locations[1].refs[0].points_to(&commits[0]));
    assert!(!locations[1].refs[0].points_to(&commits[1]));
}

#[test]
fn reads_commit_author_from_current_repository_configuration() {
    let dir = init();
    let repo = Repository::open(dir.path()).unwrap();
    assert_eq!(
        repo.author_identity().unwrap(),
        "GitUI Test <test@example.com>"
    );
    git(dir.path(), &["config", "author.name", "Personal Author"]);
    git(
        dir.path(),
        &["config", "author.email", "author@example.com"],
    );
    assert_eq!(
        repo.author_identity().unwrap(),
        "Personal Author <author@example.com>"
    );
    git(dir.path(), &["config", "--unset", "author.name"]);
    git(dir.path(), &["config", "--unset", "author.email"]);
    assert_eq!(
        repo.author_identity().unwrap(),
        "GitUI Test <test@example.com>"
    );
}

fn repository_with_remote() -> (TempDir, TempDir) {
    let local = init();
    let remote = tempdir().unwrap();
    git(remote.path(), &["init", "--bare", "-b", "main"]);
    git(
        local.path(),
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    );
    git(local.path(), &["commit", "--allow-empty", "-m", "Initial"]);
    git(local.path(), &["push", "-u", "origin", "main"]);
    (local, remote)
}

fn tracking_clone(remote: &Path) -> TempDir {
    let clone = init();
    git(
        clone.path(),
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(clone.path(), &["fetch", "origin"]);
    git(
        clone.path(),
        &["switch", "-c", "topic", "--track", "origin/main"],
    );
    clone
}

#[test]
fn fetches_pulls_and_pushes_only_the_tracked_branch() {
    let (source, remote) = repository_with_remote();
    let target = tracking_clone(remote.path());
    let repo = Repository::open(target.path()).unwrap();
    let tracking = repo.sync_targets().unwrap();
    for action in [
        SyncAction::Fetch,
        SyncAction::Pull,
        SyncAction::Push,
        SyncAction::CheckPush,
    ] {
        assert!(tracking.allows(action));
    }
    assert_eq!(tracking.upstream_label().as_deref(), Some("origin/main"));

    git(
        source.path(),
        &["commit", "--allow-empty", "-m", "Remote update"],
    );
    git(source.path(), &["push", "origin", "main"]);
    repo.sync(SyncAction::Fetch, &tracking).unwrap();
    assert_eq!(repo.recent_commits().unwrap()[0].subject, "Initial");
    git(target.path(), &["config", "pull.squash", "true"]);
    repo.sync(SyncAction::Pull, &tracking).unwrap();
    assert_eq!(repo.recent_commits().unwrap()[0].subject, "Remote update");

    git(
        target.path(),
        &["commit", "--allow-empty", "-m", "Local update"],
    );
    git(
        target.path(),
        &[
            "-c",
            "tag.gpgSign=false",
            "tag",
            "-a",
            "local-tag",
            "-m",
            "Do not send",
        ],
    );
    git(target.path(), &["config", "push.followTags", "true"]);
    let preview = repo
        .sync(SyncAction::CheckPush, &tracking)
        .unwrap()
        .unwrap();
    assert!(preview.contains("refs/heads/topic:refs/heads/main"));
    git(source.path(), &["fetch", "origin"]);
    git(source.path(), &["merge", "--ff-only", "origin/main"]);
    assert_eq!(
        Repository::open(source.path())
            .unwrap()
            .recent_commits()
            .unwrap()[0]
            .subject,
        "Remote update"
    );

    repo.sync(SyncAction::Push, &tracking).unwrap();
    let witness = tracking_clone(remote.path());
    let witness = Repository::open(witness.path()).unwrap();
    assert_eq!(witness.recent_commits().unwrap()[0].subject, "Local update");
    assert!(witness.locations().unwrap()[2].refs.is_empty());
}

#[test]
fn sync_rejects_diverged_histories_and_stale_upstreams() {
    let (source, remote) = repository_with_remote();
    let clone = tracking_clone(remote.path());
    let repo = Repository::open(clone.path()).unwrap();
    let tracking = repo.sync_targets().unwrap();
    git(
        source.path(),
        &["commit", "--allow-empty", "-m", "Remote update"],
    );
    git(source.path(), &["push", "origin", "main"]);
    git(
        clone.path(),
        &["commit", "--allow-empty", "-m", "Local update"],
    );
    git(clone.path(), &["config", "pull.rebase", "true"]);
    assert!(repo.sync(SyncAction::Pull, &tracking).is_err());
    assert!(repo.sync(SyncAction::Push, &tracking).is_err());
    assert_eq!(repo.recent_commits().unwrap()[0].subject, "Local update");
    git(
        clone.path(),
        &["switch", "-c", "other", "--track", "origin/main"],
    );
    assert!(
        repo.sync(SyncAction::Push, &tracking)
            .unwrap_err()
            .to_string()
            .contains("upstream changed")
    );
}

#[test]
fn fetch_is_available_without_an_upstream_but_requires_a_remote() {
    let local = init();
    let repo = Repository::open(local.path()).unwrap();
    assert!(!repo.sync_targets().unwrap().allows(SyncAction::Fetch));
    let (repo_dir, _remote) = repository_with_remote();
    let repo = Repository::open(repo_dir.path()).unwrap();
    git(repo_dir.path(), &["switch", "--detach", "HEAD"]);
    let targets = repo.sync_targets().unwrap();
    assert!(targets.allows(SyncAction::Fetch));
    for action in [SyncAction::Pull, SyncAction::Push, SyncAction::CheckPush] {
        assert!(!targets.allows(action));
        assert!(repo.sync(action, &targets).is_err());
    }
}

#[test]
fn rejects_non_repositories() {
    let dir = tempdir().unwrap();
    assert!(Repository::open(dir.path()).is_err());
}
