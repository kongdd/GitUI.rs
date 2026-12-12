use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use gitui_rs::git::{
    Repository,
    WorktreeAction::{Lock, Move, Open, Remove, Unlock},
    WorktreeCheckout::{Detached, Existing, New},
    WorktreeEntry,
};
use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git").current_dir(root).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim_end().to_owned()
}

fn repository() -> (TempDir, Repository) {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main");
    fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q", "-b", "main"]);
    git(&main, &["config", "user.name", "Worktree Test"]);
    git(&main, &["config", "user.email", "test@example.test"]);
    git(&main, &["config", "commit.gpgsign", "false"]);
    git(&main, &["config", "core.autocrlf", "false"]);
    git(&main, &["config", "core.hooksPath", ".git/no-hooks"]);
    fs::write(main.join("file.txt"), "initial\n").unwrap();
    fs::write(main.join(".gitignore"), "*.env\n").unwrap();
    git(&main, &["add", "."]);
    git(&main, &["commit", "-qm", "initial"]);
    (dir, Repository::open(&main).unwrap())
}

fn entry(repo: &Repository, path: &Path) -> WorktreeEntry {
    repo.worktrees().unwrap().entries.into_iter().find(|item| item.path == path).unwrap()
}

fn detached(repo: &Repository, name: &str) -> PathBuf {
    let added = repo.add_worktree(Path::new(name), Detached("HEAD")).unwrap();
    assert!(added.warning.is_none());
    Repository::open(&added.path).unwrap().root().to_owned()
}

#[test]
fn adds_existing_new_and_detached_worktrees_without_reusing_occupied_branches() {
    let (_dir, repo) = repository();
    let root = repo.root();
    git(root, &["branch", "feature"]);
    git(root, &["tag", "feature"]);
    let start = repo.head_id().unwrap().unwrap();
    git(root, &["commit", "--allow-empty", "-qm", "second"]);

    let before = repo.worktrees().unwrap();
    assert!(!before.branch_available("main"));
    assert!(before.branch_available("feature"));
    let feature = repo.add_worktree(Path::new("../with spaces"), Existing("feature")).unwrap();
    let feature = Repository::open(&feature.path).unwrap();
    assert!(!repo.same_location(&feature));
    let after = repo.worktrees().unwrap();
    assert_eq!(after, feature.worktrees().unwrap());
    assert!(!after.branch_available("feature"));
    assert_eq!(entry(&repo, feature.root()).branch.as_deref(), Some("feature"));
    let collision = repo.add_worktree(Path::new("../collision"), Existing("feature")).unwrap_err();
    assert!(collision.to_string().contains("already"), "{collision:#}");
    assert!(!root.join("../collision").exists());

    let created = repo
        .add_worktree(Path::new("../new"), New { branch: "new/branch", start: &start })
        .unwrap();
    let created = Repository::open(&created.path).unwrap();
    let new = entry(&repo, created.root());
    assert_eq!(new.branch.as_deref(), Some("new/branch"));
    assert_eq!(new.head.as_deref(), Some(start.as_str()));

    let name = if cfg!(windows) { "../detached tree" } else { "../detached\ntree" };
    let added = repo.add_worktree(Path::new(name), Detached("main~1")).unwrap();
    let target = Repository::open(&added.path).unwrap();
    let detached = entry(&repo, target.root());
    assert_eq!(detached.head.as_deref(), Some(start.as_str()));
    assert_eq!(detached.branch, None);
    repo.act_on_worktree(target.root(), Open).unwrap();
}

#[test]
fn menus_distinguish_main_current_locked_and_unavailable_rows() {
    let (_dir, repo) = repository();
    let linked_path = detached(&repo, "../linked");
    let linked = Repository::open(&linked_path).unwrap();
    let stale = detached(&repo, "../stale");
    fs::remove_dir_all(&stale).unwrap();
    let main = entry(&repo, repo.root());
    assert!(main.main);
    assert_eq!(main.actions(true), []);
    assert_eq!(main.actions(false), [Open]);
    assert_eq!(entry(&repo, &linked_path).actions(false), [Open, Lock, Remove, Move]);
    assert_eq!(entry(&repo, &linked_path).actions(true), [Lock]);
    assert!(linked.act_on_worktree(&linked_path, Remove).is_err());
    assert!(linked.act_on_worktree(repo.root(), Lock).is_err());

    linked.act_on_worktree(&linked_path, Lock).unwrap();
    let locked = entry(&repo, &linked_path);
    assert!(locked.locked);
    assert_eq!(locked.actions(true), [Unlock]);
    assert_eq!(locked.actions(false), [Open, Unlock]);
    assert!(repo.act_on_worktree(&linked_path, Remove).is_err());
    repo.act_on_worktree(&linked_path, Unlock).unwrap();
    assert!(!entry(&repo, &linked_path).locked);
    git(repo.root(), &["worktree", "lock", "--reason", "another\nline", "../linked"]);
    fs::remove_dir_all(&linked_path).unwrap();
    let missing = entry(&repo, &linked_path);
    assert!(missing.locked);
    assert!(!missing.available);
    assert_eq!(missing.actions(false), []);
    let stale_entry = entry(&repo, &stale);
    assert!(stale_entry.prunable);
    assert_eq!(stale_entry.actions(false), []);
    assert!(repo.act_on_worktree(&stale, Open).is_err());
}

#[test]
fn moving_preserves_edits_and_rejects_unsafe_destinations_and_stale_actions() {
    let (_dir, repo) = repository();
    let source = detached(&repo, "../old");
    let target = source.with_file_name("new name");
    fs::write(source.join("file.txt"), "draft").unwrap();
    assert!(repo.move_worktree(repo.root(), &target).is_err());
    assert!(repo.move_worktree(&source, repo.root()).is_err());
    assert!(repo.move_worktree(&source, &source.join("nested")).is_err());
    assert!(repo.move_worktree(&source, &repo.root().join(".git/hidden")).is_err());
    repo.act_on_worktree(&source, Lock).unwrap();
    assert!(repo.move_worktree(&source, &target).is_err());
    repo.act_on_worktree(&source, Unlock).unwrap();
    repo.move_worktree(&source, &target).unwrap();
    assert!(!source.exists());
    assert!(entry(&repo, &target).available);
    assert_eq!(fs::read_to_string(target.join("file.txt")).unwrap(), "draft");
    assert!(repo.move_worktree(&source, &target).is_err());
}

#[test]
fn repair_accepts_a_relocated_worktree_but_not_a_copy_or_another_repository() {
    let (_dir, repo) = repository();
    let source = detached(&repo, "../old");
    let target = source.with_file_name("relocated worktree");
    fs::create_dir(&target).unwrap();
    fs::copy(source.join(".git"), target.join(".git")).unwrap();
    assert!(repo.repair_worktree(&target).is_err());
    fs::remove_dir_all(&target).unwrap();
    fs::rename(&source, &target).unwrap();
    let (_other_dir, other) = repository();
    assert!(other.repair_worktree(&target).is_err());
    repo.repair_worktree(&target).unwrap();
    assert!(entry(&repo, &target).available);
    assert_eq!(repo.worktrees().unwrap().entries.len(), 2);
}

#[test]
fn repair_reconnects_linked_worktrees_after_the_main_repository_moves() {
    let (_dir, repo) = repository();
    let linked = detached(&repo, "../linked");
    let new_main = repo.root().with_file_name("renamed");
    fs::rename(repo.root(), &new_main).unwrap();
    let moved = Repository::open(&new_main).unwrap();
    assert!(!entry(&moved, &linked).available);
    moved.repair_worktree(&linked).unwrap();
    assert!(entry(&moved, &linked).available);
}

#[test]
fn prune_protects_staged_content_and_unreferenced_commits() {
    let (_dir, repo) = repository();
    let path = detached(&repo, "../staged");
    fs::write(path.join("file.txt"), "changes").unwrap();
    git(&path, &["add", "file.txt"]);
    let moved = path.with_file_name("moved");
    fs::rename(&path, &moved).unwrap();
    let error = repo.preview_worktree_prune().unwrap_err();
    assert!(error.to_string().contains("staged changes"), "{error:#}");
    repo.repair_worktree(&moved).unwrap();
    git(&moved, &["commit", "-qm", "detached commit"]);
    fs::rename(&moved, &path).unwrap();
    let error = repo.preview_worktree_prune().unwrap_err();
    assert!(error.to_string().contains("Detached HEAD"), "{error:#}");
}

#[test]
fn prune_rechecks_the_preview_and_keeps_locked_or_live_worktrees() {
    let (_dir, repo) = repository();
    let locked = detached(&repo, "../locked");
    repo.act_on_worktree(&locked, Lock).unwrap();
    fs::remove_dir_all(&locked).unwrap();
    let live = detached(&repo, "../live");
    let stale = detached(&repo, "../gone");
    fs::remove_dir_all(&stale).unwrap();
    let plan = repo.preview_worktree_prune().unwrap();
    assert_eq!(plan.paths().len(), 1);
    assert!(plan.paths()[0].ends_with("gone"));
    let second = detached(&repo, "../another");
    fs::remove_dir_all(&second).unwrap();
    assert!(repo.prune_worktrees(&plan).is_err());
    let updated = repo.preview_worktree_prune().unwrap();
    assert_eq!(updated.paths().len(), 2);
    repo.prune_worktrees(&updated).unwrap();
    let list = repo.worktrees().unwrap();
    assert_eq!(list.entries.len(), 3);
    assert!(list.entries.iter().any(|e| e.locked && e.path.ends_with("locked")));
    assert!(entry(&repo, &live).available);
}

#[test]
fn prune_refuses_external_locks_repairs_and_in_progress_index_writes() {
    let (_dir, repo) = repository();
    let source = detached(&repo, "../shared");
    let moved = source.with_file_name("off site");
    fs::rename(&source, &moved).unwrap();
    let plan = repo.preview_worktree_prune().unwrap();
    git(repo.root(), &["worktree", "lock", "../shared"]);
    assert!(repo.prune_worktrees(&plan).is_err());
    git(repo.root(), &["worktree", "unlock", "../shared"]);
    let lock = repo.root().join(".git/worktrees/shared/index.lock");
    fs::write(&lock, "busy").unwrap();
    assert!(repo.prune_worktrees(&plan).is_err());
    fs::remove_file(lock).unwrap();
    git(repo.root(), &["worktree", "repair", "../off site"]);
    assert!(repo.prune_worktrees(&plan).is_err());
    assert!(entry(&repo, &moved).available);
}

fn archive_batch(common: &Path) -> PathBuf {
    fs::read_dir(common)
        .unwrap()
        .flatten()
        .find(|d| d.file_name().to_string_lossy().starts_with("gitui-pruned-"))
        .unwrap()
        .path()
}

#[test]
fn prune_archives_only_the_reviewed_registration_and_preserves_its_index() {
    let (_dir, repo) = repository();
    let path = detached(&repo, "../archive");
    let common = repo.root().join(".git");
    let admin = common.join("worktrees/archive");
    let index = fs::read(admin.join("index")).unwrap();
    fs::remove_dir_all(path).unwrap();
    let plan = repo.preview_worktree_prune().unwrap();
    let live = detached(&repo, "../concurrent");
    repo.prune_worktrees(&plan).unwrap();
    assert!(entry(&repo, &live).available);
    let backup = archive_batch(&common).join("archive");
    assert_eq!(fs::read(backup.join("index")).unwrap(), index);
    assert!(!admin.exists());
    assert!(repo.prune_worktrees(&plan).is_err());
}

#[test]
fn restore_reconnects_a_returned_checkout_without_recreating_files() {
    let (_dir, repo) = repository();
    let original = detached(&repo, "../offline");
    let away = original.with_file_name("disconnected");
    fs::write(original.join("file.txt"), "draft").unwrap();
    fs::rename(&original, &away).unwrap();
    repo.prune_worktrees(&repo.preview_worktree_prune().unwrap()).unwrap();
    let archive = repo.worktrees().unwrap().archives.remove(0);
    assert!(!archive.expired());
    assert!(
        repo.trash_worktree_archives(std::slice::from_ref(&archive), |_| panic!("too young"))
            .is_err()
    );
    fs::create_dir(&original).unwrap();
    assert!(repo.restore_worktree_archive(&archive).is_err());
    fs::remove_dir(&original).unwrap();
    fs::rename(away, &original).unwrap();
    repo.restore_worktree_archive(&archive).unwrap();
    assert!(entry(&repo, &original).available);
    assert_eq!(fs::read_to_string(original.join("file.txt")).unwrap(), "draft");
    assert!(repo.worktrees().unwrap().archives.is_empty());
    assert!(repo.restore_worktree_archive(&archive).is_err());
}

#[test]
fn restore_rejects_a_foreign_repository_and_reused_id() {
    let (_dir, repo) = repository();
    let (_other, foreign) = repository();
    let original = detached(&repo, "../topic");
    fs::remove_dir_all(&original).unwrap();
    repo.prune_worktrees(&repo.preview_worktree_prune().unwrap()).unwrap();
    let archive = repo.worktrees().unwrap().archives.remove(0);
    assert!(foreign.restore_worktree_archive(&archive).is_err());
    let new = detached(&repo, "../other/topic");
    assert!(repo.restore_worktree_archive(&archive).is_err());
    assert!(entry(&repo, &new).available);
    assert_eq!(repo.worktrees().unwrap().archives.len(), 1);
}

#[cfg(unix)]
#[test]
fn cleanup_moves_only_confirmed_expired_records_to_trash() {
    use std::time::{Duration, SystemTime};

    let (dir, repo) = repository();
    let common = repo.root().join(".git");
    for name in ["../first", "../second"] {
        fs::remove_dir_all(detached(&repo, name)).unwrap();
    }
    repo.prune_worktrees(&repo.preview_worktree_prune().unwrap()).unwrap();
    let batch = archive_batch(&common);
    fs::write(batch.join("keep"), "unrelated").unwrap();
    let old = SystemTime::now() - Duration::from_secs(31 * 86400);
    fs::File::open(&batch).unwrap().set_modified(old).unwrap();
    let preview = repo.worktrees().unwrap().archives;
    assert_eq!(preview.len(), 2);
    assert!(preview.iter().all(|a| a.expired()));
    let trash = dir.path().join("trash");
    fs::create_dir(&trash).unwrap();
    repo.trash_worktree_archives(&preview, |path| {
        Ok(fs::rename(path, trash.join(path.file_name().unwrap()))?)
    })
    .unwrap();
    assert_eq!(fs::read_dir(trash).unwrap().count(), 2);
    assert!(batch.join("keep").is_file());
    assert!(repo.trash_worktree_archives(&preview, |_| panic!("stale")).is_err());
}

#[test]
fn prune_does_not_detach_a_worktree_that_disappears_during_confirmation() {
    let (_dir, repo) = repository();
    let gone = detached(&repo, "../gone");
    let live = detached(&repo, "../live");
    fs::remove_dir_all(gone).unwrap();
    let plan = repo.preview_worktree_prune().unwrap();
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            start.wait();
            git(repo.root(), &["worktree", "move", "../live", "../new-location"]);
            fs::rename(live.with_file_name("new-location"), &live).unwrap();
        });
        start.wait();
        // Either refuse the changed preview or archive only the original target.
        let _ = repo.prune_worktrees(&plan);
    });
    let entries = repo.worktrees().unwrap().entries;
    assert!(entries.iter().any(|e| e.path.ends_with("new-location") && e.prunable));
    repo.repair_worktree(&live).unwrap();
    assert!(entry(&repo, &live).available);
}

#[test]
fn removal_preserves_tracked_untracked_and_ignored_files() {
    let (_dir, repo) = repository();
    let path = detached(&repo, "../remove");
    let tracked = path.join("file.txt");
    let untracked = path.join("untracked.txt");
    let ignored = path.join("local.env");
    fs::write(&tracked, "changes").unwrap();
    let dirty = repo.act_on_worktree(&path, Remove).unwrap_err();
    assert!(dirty.to_string().contains("modified"), "{dirty:#}");
    assert_eq!(fs::read_to_string(&tracked).unwrap(), "changes");
    assert!(entry(&repo, &path).available);
    git(&path, &["restore", "file.txt"]);
    git(&path, &["config", "status.showUntrackedFiles", "no"]);
    fs::write(&untracked, "untracked").unwrap();
    let error = repo.act_on_worktree(&path, Remove).unwrap_err();
    assert!(error.to_string().contains("untracked or ignored files"));
    assert_eq!(fs::read_to_string(&untracked).unwrap(), "untracked");
    fs::remove_file(untracked).unwrap();
    fs::write(&ignored, "ignored").unwrap();
    let error = repo.act_on_worktree(&path, Remove).unwrap_err();
    assert!(error.to_string().contains("ignored files"));
    assert_eq!(fs::read_to_string(&ignored).unwrap(), "ignored");
    fs::remove_file(ignored).unwrap();
    repo.act_on_worktree(&path, Remove).unwrap();
    assert!(!path.exists());
    assert_eq!(repo.worktrees().unwrap().entries.len(), 1);
}

#[test]
fn removal_preserves_files_hidden_by_index_flags() {
    let (_dir, repo) = repository();
    let path = detached(&repo, "../hidden-edits");
    for (flag, clear) in
        [("--assume-unchanged", "--no-assume-unchanged"), ("--skip-worktree", "--no-skip-worktree")]
    {
        git(&path, &["update-index", flag, "file.txt"]);
        let file = path.join("file.txt");
        fs::write(&file, "hidden edits").unwrap();
        let error = repo.act_on_worktree(&path, Remove).unwrap_err();
        assert!(error.to_string().contains("Git may hide edits"), "{error:#}");
        assert_eq!(fs::read_to_string(file).unwrap(), "hidden edits");
        git(&path, &["update-index", clear, "file.txt"]);
        git(&path, &["restore", "file.txt"]);
    }
    repo.act_on_worktree(&path, Remove).unwrap();
}

#[test]
fn removal_requires_a_retained_ref_for_detached_commits() {
    let (_dir, repo) = repository();
    let path = detached(&repo, "../detached");
    git(&path, &["commit", "--allow-empty", "-qm", "only in detached HEAD"]);
    let head = git(&path, &["rev-parse", "HEAD"]);
    let error = repo.act_on_worktree(&path, Remove).unwrap_err();
    assert!(error.to_string().contains("Create a branch"), "{error:#}");
    assert!(path.exists());
    git(&path, &["branch", "retained", &head]);
    repo.act_on_worktree(&path, Remove).unwrap();
    assert_eq!(git(repo.root(), &["rev-parse", "refs/heads/retained"]), head);
}

#[cfg(unix)]
#[test]
fn a_failing_checkout_hook_reports_the_worktree_as_created_with_a_warning() {
    use std::os::unix::fs::PermissionsExt;

    let (dir, repo) = repository();
    let hooks = dir.path().join("hooks");
    fs::create_dir(&hooks).unwrap();
    let hook = hooks.join("post-checkout");
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
    git(repo.root(), &["config", "core.hooksPath", hooks.to_str().unwrap()]);
    let added = repo.add_worktree(Path::new("../with-hook"), Detached("HEAD")).unwrap();
    assert!(added.warning.is_some());
    let path = added.path.canonicalize().unwrap();
    assert!(entry(&repo, &path).available);
    assert!(repo.add_worktree(&path, Detached("HEAD")).is_err());
}

#[test]
fn paused_rebase_reserves_its_branch_and_protects_autostashed_changes() {
    let (_dir, repo) = repository();
    let path = detached(&repo, "../rebase");
    git(&path, &["switch", "-qc", "topic"]);
    fs::write(path.join("file.txt"), "committed\n").unwrap();
    git(&path, &["commit", "-qam", "topic"]);
    fs::write(path.join("file.txt"), "in progress\n").unwrap();

    // Pause on the shared base: both the index and the working tree look clean.
    git(
        &path,
        &[
            "-c",
            "sequence.editor=printf 'break\\npick HEAD\\n' >",
            "rebase",
            "-i",
            "--autostash",
            "HEAD~1",
        ],
    );
    assert!(git(&path, &["status", "--porcelain"]).is_empty());
    let row = entry(&repo, &path);
    assert_eq!(row.branch, None);
    assert!(!repo.worktrees().unwrap().branch_available("topic"));
    assert_eq!(row.actions(false), [Open, Lock]);
    assert!(repo.act_on_worktree(&path, Remove).is_err());

    let moved = path.with_file_name("moved");
    fs::rename(&path, &moved).unwrap();
    let error = repo.preview_worktree_prune().unwrap_err();
    assert!(error.to_string().contains("unfinished Git operation"), "{error:#}");
    fs::rename(moved, &path).unwrap();
    git(&path, &["rebase", "--abort"]);
    assert_eq!(fs::read_to_string(path.join("file.txt")).unwrap(), "in progress\n");
    assert_eq!(entry(&repo, &path).actions(false), [Open, Lock, Remove, Move]);
    git(&path, &["switch", "--detach"]);
    assert!(repo.worktrees().unwrap().branch_available("topic"));
}

#[test]
fn rejects_a_worktree_with_a_replaced_git_pointer() {
    let (_dir, repo) = repository();
    let a = detached(&repo, "../a");
    let b = detached(&repo, "../b");
    fs::copy(b.join(".git"), a.join(".git")).unwrap();
    let broken = entry(&repo, &a);
    assert!(!broken.available);
    assert_eq!(broken.actions(false), []);
    assert_eq!(entry(&repo, &b).actions(false), [Open, Lock, Remove, Move]);
    assert!(repo.act_on_worktree(&a, Open).is_err());
    let error = repo.act_on_worktree(&a, Remove).unwrap_err();
    assert!(error.to_string().contains("does not point back"), "{error:#}");
    assert!(a.exists() && b.exists());
    assert_eq!(repo.worktrees().unwrap().entries.len(), 3);
}
