use super::*;
use crate::git::{
    Change, ChangeSide, CommitMode, HunkAction, RefGroup,
    history::{
        BranchAction, BranchDelete, CommitAction, HistoryEdit, HistoryOperation, history_edits,
    },
    text,
};

fn worktree() -> (tempfile::TempDir, Repository) {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let ssh = mock_ssh(
        &home,
        r#"
case "$command" in
    *'Remote GitUI Trash requires python3.'*)
        if [ "$(printf '%s' "$command" | wc -c)" -ge 8192 ]; then
            echo 'SSH Trash command exceeded the macOS mux buffer' >&2
            exit 255
        fi ;;
esac
"#,
    );
    let repo = check_worktree(&ssh, &home);
    configure_author(repo.root());
    (temp, repo)
}

pub(super) fn configure_author(root: &Path) {
    for (key, value) in [
        ("user.name", "SSH Tester"),
        ("user.email", "ssh@example.org"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git(root, &["config", key, value]);
    }
}

fn change(repo: &Repository, area: Area) -> Change {
    repo.changes().unwrap().into_iter().find(|change| change.area == area).unwrap()
}

pub(super) fn commit_round_trip(repo: &Repository) {
    let before = repo.head_id().unwrap().unwrap();
    repo.change_index(&change(repo, Area::Staged)).unwrap();
    assert!(repo.changes().unwrap().iter().all(|change| change.area != Area::Staged));
    let files = repo.changes().unwrap();
    assert_eq!(files.len(), 4);
    repo.change_index_batch(&files).unwrap();
    let diff = repo.staged_diff(4096).unwrap();
    assert!(String::from_utf8_lossy(&diff).contains("+after"));
    assert!(repo.staged_diff(1).is_err());
    let message = "Remote's subject\n\nBody with $HOME and `literal text`.";
    repo.commit(message).unwrap();
    let head = repo.recent_commits().unwrap().remove(0);
    assert_eq!(head.parents, [before]);
    assert_eq!(repo.commit_message(head.id()).unwrap().trim_end(), message);
    assert_eq!(repo.author_identity().unwrap(), "SSH Tester <ssh@example.org>");
    assert!(repo.changes().unwrap().is_empty());
}

#[test]
fn reads_ssh_branch_and_paths_in_one_request() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    let ssh = mock_ssh(&root, r#"printf 'request: %s\n' "$command" >>"${0%/*}/requests""#);
    fs::write(root.join("pending\nfile"), "change").unwrap();
    let SshVisit::Repository(repo, initial) = ssh.visit(&root).unwrap() else {
        panic!("expected a repository");
    };
    let log = fs::read_to_string(root.join("requests")).unwrap();
    assert_eq!(log.lines().filter(|line| line.starts_with("request: ")).count(), 1);
    assert_eq!(log.matches("'status'").count(), 1);
    assert_eq!(initial.local_branch(), Some("main"));
    assert!(initial.changes.iter().any(|c| c.file.path == Path::new("pending\nfile")));
    let requests = root.join("requests");
    let status = |expected| {
        fs::write(&requests, "").unwrap();
        let status = repo.status_paths().unwrap();
        assert_eq!(status.local_branch(), expected);
        let log = fs::read_to_string(&requests).unwrap();
        let [request] = log.lines().collect::<Vec<_>>().try_into().unwrap();
        assert!(request.contains("'status'") && request.contains("'--no-ahead-behind'"));
        assert!(status.changes.iter().any(|c| c.file.path == Path::new("pending\nfile")));
    };
    status(Some("main")); // Unborn.
    configure_author(&root);
    git(&root, &["commit", "--allow-empty", "-qm", "Initial"]);
    git(&root, &["remote", "add", "origin", root.to_str().unwrap()]);
    git(&root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(&root, &["branch", "--set-upstream-to", "origin/main"]);
    git(&root, &["commit", "--allow-empty", "-qm", "Ahead of origin"]);
    status(Some("main"));
    git(&root, &["switch", "--detach"]);
    status(None);
}

#[test]
fn stages_unstages_and_commits_over_ssh() {
    let (_temp, repo) = worktree();
    commit_round_trip(&repo);
}

#[test]
fn moves_a_committed_addition_to_staged_over_ssh() {
    let (_temp, repo) = worktree();
    commit_round_trip(&repo);
    let head = repo.head_id().unwrap().unwrap();
    let path = Path::new("untracked ' other\t\nfile");

    repo.stage_commit_file(&head, "main", path).unwrap();

    let commit = repo.head_summary().unwrap().unwrap();
    assert_eq!(commit.files.len(), 3);
    assert_eq!(commit.subject, "Remote's subject");
    let changes = repo.changes().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].area, Area::Staged);
    assert_eq!(changes[0].file.path, path);
}

#[test]
fn ssh_commits_use_remote_hooks_and_support_amend_and_no_verify() {
    let (temp, repo) = worktree();
    let bin = temp.path().join(".local/bin");
    let hooks = repo.root().join(".git/hooks");
    for (path, script) in [
        (bin.join("gitui-test-hook-tool"), "#!/bin/sh\necho 'rejected by remote tool'\nexit 1\n"),
        (hooks.join("pre-commit"), "#!/bin/sh\nexec gitui-test-hook-tool\n"),
    ] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let before = repo.head_id().unwrap().unwrap();
    for mode in [CommitMode::Normal, CommitMode::Amend] {
        let error = repo.commit_with_mode(mode, "rejected").unwrap_err();
        assert!(error.to_string().contains("rejected by remote tool"), "{error}");
    }
    let error = repo
        .act_on_commit(CommitAction::EditMessage, &before, Some(&before), Some("main"), "rejected")
        .unwrap_err();
    assert!(error.to_string().contains("rejected by remote tool"), "{error}");
    assert_eq!(repo.head_id().unwrap().as_deref(), Some(before.as_str()));
    assert_eq!(
        repo.changes().unwrap().iter().filter(|change| change.area == Area::Staged).count(),
        1
    );
    repo.commit_with_mode(CommitMode::NoVerify, "skips hook").unwrap();
    repo.commit_with_mode(CommitMode::AmendNoVerify, "amends remotely").unwrap();
    assert_eq!(repo.recent_commits().unwrap().len(), 2);
    let commit = repo.recent_commits().unwrap().remove(0);
    assert_eq!(repo.commit_message(commit.id()).unwrap().trim_end(), "amends remotely");
}

#[test]
fn stages_diff_hunks_and_reads_bounded_file_contents_over_ssh() {
    let (_temp, repo) = worktree();
    let working = change(&repo, Area::Working);
    assert_eq!(repo.change_contents(&working, ChangeSide::Before, 8).unwrap(), b"before\n");
    assert_eq!(repo.change_contents(&working, ChangeSide::After, 6).unwrap(), b"after\n");
    assert!(repo.change_contents(&working, ChangeSide::After, 5).is_none());
    let patch = repo.diff(&working).unwrap();
    let header = patch.lines().find(|line| line.starts_with("@@ ")).unwrap();
    assert!(repo.can_edit_hunks(&working, &patch));
    assert!(!repo.can_edit_hunks(&change(&repo, Area::Staged), &patch));
    repo.edit_hunk(&working, &patch, header, HunkAction::Stage).unwrap();
    assert!(
        repo.changes()
            .unwrap()
            .iter()
            .any(|c| c.file.path == working.file.path && c.area == Area::Staged)
    );
    assert!(repo.edit_hunk(&working, &patch, header, HunkAction::Discard).is_err());
}

#[test]
fn capped_ssh_output_stops_an_unbounded_producer() {
    let (_temp, repo) = worktree();
    let ssh = repo.ssh.as_ref().unwrap();
    let prefix = ssh.git_limited(repo.root(), ["-c", "alias.stream=!exec yes a", "stream"], 64);
    assert_eq!(prefix.unwrap(), b"a\n".repeat(32));
    assert!(ssh.git_limited(repo.root(), ["cat-file", "blob", "invalid-object"], 64).is_err());
}

#[test]
fn remote_trash_handles_path_replacements_during_move() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = Command::new("python3")
        .arg("-I")
        .arg(root.join("tests/git/ssh/trash.py"))
        .arg(root.join("src/git/ssh/trash.py"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn discards_and_deletes_to_remote_trash_without_overwriting_new_edits() {
    let (_temp, repo) = worktree();
    trash_round_trip(&repo);
}

pub(super) fn trash_round_trip(repo: &Repository) {
    assert!(repo.remote_trash_entries().unwrap().is_empty());
    let working = change(repo, Area::Working);
    let untracked = repo
        .changes()
        .unwrap()
        .into_iter()
        .find(|change| {
            change.area == Area::Untracked && change.file.path.to_string_lossy().contains('\n')
        })
        .unwrap();
    let path = repo.root().join(&working.file.path);
    let plan = repo.prepare_discard(std::slice::from_ref(&working)).unwrap();
    fs::write(&path, "new edit\n").unwrap();
    let local_trash = |_: &Path| panic!("remote path passed to local Trash");
    assert!(plan.apply(local_trash).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"new edit\n");
    repo.prepare_discard(std::slice::from_ref(&working)).unwrap().apply(local_trash).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"before\n");
    let deleted = repo.root().join(&untracked.file.path);
    let contents = fs::read(&deleted).unwrap();
    let delete = || repo.prepare_delete(std::slice::from_ref(&untracked)).unwrap();
    let stale = delete();
    fs::write(&deleted, "later save\n").unwrap();
    assert!(stale.apply(local_trash).is_err());
    assert_eq!(fs::read(&deleted).unwrap(), b"later save\n");
    fs::write(&deleted, &contents).unwrap();
    delete().apply(local_trash).unwrap();
    assert!(!deleted.exists());

    let entries = repo.remote_trash_entries().unwrap();
    assert_eq!(entries.len(), 2);
    let entry =
        |change: &Change| entries.iter().find(|entry| entry.path() == change.file.path).unwrap();
    repo.restore_remote_trash(entry(&untracked)).unwrap();
    assert_eq!(fs::read(&deleted).unwrap(), contents);
    assert!(repo.restore_remote_trash(entry(&working)).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"before\n");
    assert_eq!(repo.remote_trash_entries().unwrap().len(), 1);
    fs::remove_file(&path).unwrap();
    repo.restore_remote_trash(entry(&working)).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new edit\n");
    assert!(repo.remote_trash_entries().unwrap().is_empty());
    fs::write(path, "after\n").unwrap();
}

#[test]
fn edits_earlier_commits_and_controls_rebases_over_ssh() {
    let (_temp, repo) = worktree();
    commit_round_trip(&repo);
    let plan = |action: HistoryEdit| {
        let commits = repo.recent_commits().unwrap();
        let head = repo.head_id().unwrap();
        let ancestors = repo.history_ancestors(&commits, head.as_deref(), None).unwrap();
        history_edits(&commits, head.as_deref(), &ancestors, &repo.status().unwrap(), None, &[1])
            .into_iter()
            .find(|plan| plan.action() == action)
            .unwrap()
    };
    repo.edit_history(&plan(HistoryEdit::Message), "Earlier's new message").unwrap();
    let head = repo.head_id().unwrap();
    let parent = repo.recent_commits().unwrap().remove(1);
    assert_eq!(repo.commit_message(parent.id()).unwrap().trim_end(), "Earlier's new message");
    let plan = plan(HistoryEdit::Contents);
    for abort in [true, false] {
        repo.edit_history(&plan, "").unwrap();
        assert_eq!(repo.history_operation().unwrap(), Some(HistoryOperation::Rebase));
        repo.finish_history_rebase(abort).unwrap();
        assert_eq!(repo.history_operation().unwrap(), None);
        if abort {
            assert_eq!(repo.head_id().unwrap(), head);
        }
        assert_eq!(repo.recent_commits().unwrap().len(), 2);
        assert!(repo.changes().unwrap().is_empty());
    }
}

#[test]
fn publishes_with_the_ssh_hosts_github_account_and_never_reuses_it_on_another_host() {
    use crate::git::github::{GitHub, Visibility};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    git(&root, &["init", "-b", "main"]);
    configure_author(&root);
    git(&root, &["commit", "--allow-empty", "-m", "initial"]);
    let bare = root.join("published.git");
    git(&root, &["init", "--bare", bare.to_str().unwrap()]);
    let url = "https://github.com/remote-user/project";
    git(&root, &["config", &format!("url.{}.insteadOf", bare.display()), &format!("{url}.git")]);
    let ssh = mock_ssh(&root, r#"export PATH="${0%/*}:$PATH" ON_REMOTE=1 GIT_ALLOW_PROTOCOL=file"#);
    let gh = root.join("gh");
    fs::write(
        &gh,
        r#"#!/bin/sh
set -eu
[ "$ON_REMOTE:$GH_HOST:$GH_PROMPT_DISABLED" = 1:github.com:1 ]
case "$*" in
    'api user --jq .login') echo remote-user ;;
    'repo create remote-user/project --private') touch "$HOME/created" ;;
    *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
    let mut repo = Repository { root, ssh: Some(ssh) };
    let github = GitHub::discover(&repo).unwrap();
    assert_eq!(github.owner(), "remote-user");
    repo.ssh.as_mut().unwrap().host.port = Some(2222);
    assert!(github.publish(&repo, "project", Visibility::Private).is_err());
    assert!(!repo.root().join("created").exists());
    repo.ssh.as_mut().unwrap().host.port = None;
    assert_eq!(github.publish(&repo, "project", Visibility::Private).unwrap(), url);
    assert!(repo.root().join("created").exists());
    git(&bare, &["rev-parse", "--verify", "refs/heads/main"]);
}

#[test]
fn remote_sync_uses_remote_gh_only_as_a_fallback_for_github_https() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    // Simulate a non-interactive session without the user's bin directory on PATH.
    std::os::unix::fs::symlink("/usr/bin/git", home.join("git")).unwrap();
    std::os::unix::fs::symlink("/bin/sh", home.join("sh")).unwrap();
    let ssh = mock_ssh(
        home,
        r#"export PATH="${0%/*}" LC_ALL=C GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
unset GIT_ASKPASS SSH_ASKPASS"#,
    );
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    let gh = home.join(".local/bin/gh");
    fs::write(
        &gh,
        r#"#!/bin/sh
[ "$*" = "auth git-credential get" ] && [ "$GH_PROMPT_DISABLED:$GH_HOST" = 1:github.com ] || exit 1
echo username=remote
echo password=dummy
"#,
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
    git(home, &["init", "-q"]);
    let alias = |url: &str| format!("alias.lookup=!printf 'url={url}\\n\\n' | git credential fill");
    let lookup = |url: &str| ssh.git_sync(home, ["-c", &alias(url), "lookup"]).unwrap();
    let url = "https://github.com/org/repo.git";
    assert!(text(&lookup(url).stdout).contains("username=remote"));
    assert!(!lookup("https://example.org/repo.git").status.success());
    assert!(!lookup("http://github.com/org/repo.git").status.success());

    git(home, &["config", "credential.helper", "!echo username=first; echo password=dummy"]);
    assert!(text(&lookup(url).stdout).contains("username=first"));

    git(home, &["config", "--unset", "credential.helper"]);
    fs::write(&gh, "#!/bin/sh\nexit 1\n").unwrap();
    let repo = Repository { root: home.to_owned(), ssh: Some(ssh) };
    let error = repo.sync_command(["-c", &alias(url), "lookup"]).unwrap_err();
    assert!(error.to_string().contains("GitHub credentials unavailable on lab"));
    assert!(error.to_string().contains("SSH"));
}

#[test]
fn fetches_pulls_and_pushes_from_the_remote_worktree() {
    let (temp, repo) = worktree();
    sync_round_trip(&repo, temp.path());
}

pub(super) fn sync_round_trip(repo: &Repository, directory: &Path) {
    let bare = directory.join("upstream.git");
    fs::create_dir(&bare).unwrap();
    git(&bare, &["init", "--bare", "--initial-branch=main"]);
    git(repo.root(), &["remote", "add", "origin", bare.to_str().unwrap()]);
    git(repo.root(), &["push", "--set-upstream", "origin", "main"]);
    let targets = repo.sync_targets().unwrap();
    assert_eq!(targets.upstream_label().as_deref(), Some("origin/main"));
    commit_round_trip(repo);
    repo.sync(SyncAction::Push, &targets).unwrap();
    let head = repo.head_id().unwrap();
    git(repo.root(), &["reset", "--hard", "HEAD^"]);
    assert_ne!(repo.head_id().unwrap(), head);
    repo.sync(SyncAction::Fetch, &targets).unwrap();
    repo.sync(SyncAction::Pull, &targets).unwrap();
    assert_eq!(repo.head_id().unwrap(), head);
}

fn git_text(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git").current_dir(path).args(args).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn force_delete_rejects_a_branch_moved_after_the_ssh_preflight() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let ssh = mock_ssh(
        &home,
        r#"
case "$command" in
    *"'branch' '-D'"*|*"'update-ref' "*)
        git -C "${0%/*}"/repo* branch -f topic HEAD || exit ;;
esac"#,
    );
    let repo = check_worktree(&ssh, &home);
    let root = repo.root();
    configure_author(root);
    git(root, &["branch", "topic"]);
    git(root, &["commit", "--allow-empty", "-qm", "new tip"]);
    let topic = repo
        .locations()
        .unwrap()
        .iter()
        .flat_map(RefGroup::branches)
        .find(|branch| branch.name == "topic")
        .unwrap();
    assert!(repo.delete_branch(&topic, true).is_err());
    assert_eq!(git_text(root, &["rev-parse", "topic"]), git_text(root, &["rev-parse", "HEAD"]));
}

#[test]
fn deletes_local_and_remote_branches_through_the_ssh_worktree() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let root = home.join("repo");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    configure_author(&root);
    fs::write(root.join("file.txt"), "base\n").unwrap();
    git(&root, &["add", "file.txt"]);
    git(&root, &["commit", "-qm", "base"]);
    let bare = home.join("upstream.git");
    git(&home, &["init", "--bare", "-q", "--initial-branch=main", bare.to_str().unwrap()]);
    git(&root, &["remote", "add", "origin", bare.to_str().unwrap()]);
    git(&root, &["push", "-q", "origin", "main"]);
    git(&root, &["switch", "-qc", "topic"]);
    fs::write(root.join("file.txt"), "topic\n").unwrap();
    git(&root, &["commit", "-qam", "topic"]);
    git(&root, &["push", "-q", "origin", "topic"]);
    git(&root, &["fetch", "-q", "origin"]);
    git(&root, &["switch", "-q", "main"]);
    let topic_tip = git_text(&root, &["rev-parse", "topic"]).trim().to_owned();

    let ssh = mock_ssh(&home, r#"printf '%s\n' "$command" >>"${0%/*}/remote-requests""#);
    let SshVisit::Repository(repo, _) = ssh.visit(&root).unwrap() else {
        panic!("expected a repository");
    };
    let branch = |name: &str| {
        repo.locations()
            .unwrap()
            .iter()
            .flat_map(RefGroup::branches)
            .find(|branch| branch.name == name)
            .unwrap()
    };
    let topic = branch("topic");
    let linked = home.join("linked");
    git(&root, &["worktree", "add", "-q", linked.to_str().unwrap(), "topic"]);
    assert!(repo.worktree_branches().unwrap().iter().any(|name| name == "topic"));
    assert!(repo.act_on_branch(BranchAction::ForceDelete, &topic, "").is_err());
    git(&linked, &["switch", "-q", "--detach"]);
    let admin = git_text(&linked, &["rev-parse", "--absolute-git-dir"]);
    let rebase = Path::new(admin.trim()).join("rebase-merge");
    fs::create_dir(&rebase).unwrap();
    fs::write(rebase.join("head-name"), "refs/heads/topic\n").unwrap();
    assert!(repo.delete_branch(&topic, true).is_err());
    fs::remove_dir_all(&rebase).unwrap();
    git(&root, &["worktree", "remove", linked.to_str().unwrap()]);
    assert_eq!(repo.delete_branch(&topic, false).unwrap(), BranchDelete::NotFullyMerged);
    assert_eq!(repo.delete_branch(&topic, true).unwrap(), BranchDelete::Deleted);
    assert_eq!(git_text(&root, &["branch", "--list", "topic"]).trim(), "");
    assert_eq!(git_text(&bare, &["rev-parse", "refs/heads/topic"]).trim(), topic_tip);

    git(&root, &["push", "-q", "origin", "main:remote-only"]);
    git(&root, &["fetch", "-q", "origin"]);
    let remote_topic = branch("origin/remote-only");
    repo.act_on_branch(BranchAction::Delete, &remote_topic, "").unwrap();
    assert_eq!(
        git_text(&bare, &["for-each-ref", "--format=%(refname)", "refs/heads"]).trim(),
        "refs/heads/main\nrefs/heads/topic"
    );
    let requests = fs::read_to_string(home.join("remote-requests")).unwrap();
    assert!(requests.contains("'branch'") && requests.contains("'push'"));
}
