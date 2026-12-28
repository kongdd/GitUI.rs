use std::{fs, path::Path, process::Command};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;

use gitui_rs::git::{
    Area, Change, ChangeSide, ChangeStats, CommitMode, CommitState, HunkAction, IndexAction,
    LineStats, PendingStats, RefGroup, Repository, SyncAction, history::TagAction,
};
use gitui_rs::{history_graph::HistoryGraph, patch::Patch};
use tempfile::{TempDir, tempdir};

fn git(path: &Path, args: &[&str]) -> Vec<u8> {
    let output = Command::new("git").current_dir(path).args(args).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    output.stdout
}

fn init() -> TempDir {
    let dir = tempdir().unwrap();
    let path = dir.path();
    git(path, &["init", "-b", "main"]);
    git(path, &["config", "core.autocrlf", "false"]);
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
fn status_paths_matches_the_branch_header_before_and_after_checkout() {
    let dir = init();
    let root = dir.path();
    let repo = Repository::open(root).unwrap();
    let check =
        || assert_eq!(repo.status_paths().unwrap().branch, repo.status_header().unwrap().branch);
    check();
    git(root, &["commit", "--allow-empty", "-m", "first"]);
    git(root, &["checkout", "-b", "topic", "--track", "main"]);
    check();
    git(root, &["checkout", "--detach"]);
    check();
}

#[test]
fn head_summary_distinguishes_unborn_detached_and_missing_commits() {
    let dir = init();
    let root = dir.path();
    let repo = Repository::open(root).unwrap();
    assert!(repo.head_summary().unwrap().is_none());

    git(root, &["commit", "--allow-empty", "-m", "first"]);
    git(root, &["checkout", "--detach"]);
    let id = repo.head_id().unwrap().unwrap();
    assert_eq!(repo.head_summary().unwrap().unwrap().id(), id);

    fs::remove_file(root.join(".git/objects").join(&id[..2]).join(&id[2..])).unwrap();
    assert!(repo.head_summary().is_err());
}

#[test]
fn change_contents_reads_both_git_versions_within_the_byte_limit() {
    use ChangeSide::{After, Before};

    let dir = init();
    let root = dir.path();
    let name = "some [file].png";
    let path = root.join(name);
    let repo = Repository::open(root).unwrap();
    fs::write(&path, b"head").unwrap();
    git(root, &["--literal-pathspecs", "add", name]);
    git(root, &["commit", "-m", "base"]);

    fs::write(&path, b"index").unwrap();
    git(root, &["--literal-pathspecs", "add", name]);
    fs::write(&path, b"working").unwrap();
    let read = |area, side, limit| repo.change_contents(&find(&repo, name, area), side, limit);
    assert_eq!(read(Area::Working, Before, 5).as_deref(), Some(b"index".as_slice()));
    assert_eq!(read(Area::Working, After, 7).as_deref(), Some(b"working".as_slice()));
    assert!(read(Area::Working, After, 6).is_none());
    assert_eq!(read(Area::Staged, Before, 4).as_deref(), Some(b"head".as_slice()));
    assert_eq!(read(Area::Staged, After, 5).as_deref(), Some(b"index".as_slice()));
    assert!(read(Area::Staged, After, 4).is_none());

    fs::remove_file(path).unwrap();
    assert!(read(Area::Working, After, 7).is_none());
    assert_eq!(read(Area::Working, Before, 5).as_deref(), Some(b"index".as_slice()));
    git(root, &["add", "-u"]);
    assert!(read(Area::Staged, After, 7).is_none());
    assert_eq!(read(Area::Staged, Before, 4).as_deref(), Some(b"head".as_slice()));
}

#[test]
fn change_contents_uses_the_old_path_before_a_rename() {
    let dir = init();
    let root = dir.path();
    fs::write(root.join("old.png"), b"image").unwrap();
    git(root, &["add", "old.png"]);
    git(root, &["commit", "-m", "base"]);
    git(root, &["mv", "old.png", "new.png"]);
    let repo = Repository::open(root).unwrap();
    let change = find(&repo, "new.png", Area::Staged);
    assert_eq!(change.file.old_path.as_deref(), Some(Path::new("old.png")));
    for side in [ChangeSide::Before, ChangeSide::After] {
        assert_eq!(repo.change_contents(&change, side, 5).as_deref(), Some(b"image".as_slice()));
    }
}

fn hunk_headers(patch: &str) -> impl Iterator<Item = &str> {
    patch.lines().filter(|line| line.starts_with("@@ "))
}

#[test]
fn binary_previews_show_size_and_delta_for_the_selected_versions() {
    let dir = init();
    let root = dir.path();
    let name = "data.jld2";
    let path = root.join(name);
    let repo = Repository::open(root).unwrap();
    let preview = |area| repo.change_patch(&find(&repo, name, area), false).unwrap();
    let summary = |patch: Patch| patch.lines().last().unwrap().text.to_owned();

    fs::write(&path, vec![0; 480_000]).unwrap();
    assert_eq!(
        summary(preview(Area::Untracked)),
        "<binary file changed: 468.75 KiB (+468.75 KiB)>"
    );
    git(root, &["add", name]);
    git(root, &["commit", "-m", "base"]);
    fs::write(&path, vec![0; 2_380_000]).unwrap();
    git(root, &["add", name]);
    fs::write(&path, [0; 32]).unwrap();

    let expected = "<binary file changed: 2.27 MiB (+1.81 MiB)>";
    assert_eq!(summary(preview(Area::Staged)), expected);
    assert_eq!(summary(preview(Area::Working)), "<binary file changed: 32 B (-2.27 MiB)>");
    assert!(
        repo.change_patch(&find(&repo, name, Area::Working), true)
            .unwrap()
            .lines()
            .next()
            .is_none()
    );
    git(root, &["commit", "-m", "larger blob"]);
    let commit = repo.head_summary().unwrap().unwrap();
    assert_eq!(summary(repo.commit_patch(&commit, Path::new(name)).unwrap()), expected);
}

#[cfg(unix)]
#[test]
fn binary_type_changes_use_only_the_binary_side_of_the_diff() {
    let dir = init();
    let root = dir.path();
    let path = root.join("blob");
    fs::write(&path, [0; 3]).unwrap();
    git(root, &["add", "blob"]);
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink("hello", &path).unwrap();

    let repo = Repository::open(root).unwrap();
    let summary = || {
        let patch = repo.change_patch(&find(&repo, "blob", Area::Working), false).unwrap();
        patch.lines().find(|line| patch.is_binary_summary(line)).unwrap().text.to_owned()
    };
    assert_eq!(summary(), "<binary file changed: 0 B (-3 B)>");
    git(root, &["add", "blob"]);
    fs::remove_file(&path).unwrap();
    fs::write(&path, [0; 3]).unwrap();
    assert_eq!(summary(), "<binary file changed: 3 B (+3 B)>");
}

#[test]
fn lossy_diff_preview_cannot_be_used_for_hunk_edits() {
    let dir = init();
    let root = dir.path();
    let path = root.join("legacy.txt");
    fs::write(&path, "old\n").unwrap();
    git(root, &["add", "legacy.txt"]);
    git(root, &["commit", "-m", "base"]);
    let repo = Repository::open(root).unwrap();

    fs::write(&path, b"caf\xe9\n").unwrap();
    let change = find(&repo, "legacy.txt", Area::Working);
    let patch = Patch::from_bytes(&path, repo.diff_bytes(&change).unwrap());
    assert!(patch.text().contains("+caf\u{fffd}"));
    assert!(patch.snapshot().is_none());

    fs::write(&path, "caf\u{fffd}\n").unwrap();
    let patch = Patch::from_bytes(&path, repo.diff_bytes(&change).unwrap());
    assert!(repo.can_edit_hunks(&change, patch.snapshot().unwrap()));
}

#[test]
fn hunk_edits_only_touch_the_selected_lines() {
    let dir = init();
    let root = dir.path();
    let path = root.join("some [file].txt");
    let base: String = (1..=45).map(|n| format!("line {n}\n")).collect();
    let staged = base.replace("line 4\n", "stage me\n");
    let kept = staged.replace("line 40\n", "keep me unstaged\n");
    let edited = kept.replace("line 22\n", "discard me\n");
    fs::write(&path, &base).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    git(root, &["config", "diff.noprefix", "true"]);
    fs::write(&path, &edited).unwrap();

    let repo = Repository::open(root).unwrap();
    let change = find(&repo, "some [file].txt", Area::Working);
    let patch = repo.diff(&change).unwrap();
    let mut headers = hunk_headers(&patch);
    let first = headers.next().unwrap();
    let second = headers.next().unwrap();
    assert_eq!(headers.count(), 1);
    assert!(repo.can_edit_hunks(&change, &patch));
    assert!(!repo.is_only_hunk_change(&change, &patch));
    repo.edit_hunk(&change, &patch, first, HunkAction::Stage).unwrap();
    assert_eq!(git(root, &["show", ":some [file].txt"]), staged.as_bytes());
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);

    assert!(repo.edit_hunk(&change, &patch, second, HunkAction::Discard).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    let patch = repo.diff(&change).unwrap();
    repo.edit_hunk(&change, &patch, second, HunkAction::Discard).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), kept);
    assert_eq!(git(root, &["show", ":some [file].txt"]), staged.as_bytes());
    let change = find(&repo, "some [file].txt", Area::Staged);
    assert!(!repo.can_edit_hunks(&change, &repo.diff(&change).unwrap()));
}

#[test]
fn discarding_a_deletion_hunk_restores_the_file_without_staging_it() {
    let dir = init();
    let root = dir.path();
    let path = root.join("gone.txt");
    fs::write(&path, "no final newline").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    fs::remove_file(&path).unwrap();

    let repo = Repository::open(root).unwrap();
    let change = find(&repo, "gone.txt", Area::Working);
    let patch = repo.diff(&change).unwrap();
    let header = hunk_headers(&patch).next().unwrap();
    assert!(repo.is_only_hunk_change(&change, &patch));
    repo.edit_hunk(&change, &patch, header, HunkAction::Discard).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), "no final newline");
    assert!(!repo.has_changes().unwrap());
}

#[cfg(unix)]
#[test]
fn hunk_edits_leave_the_executable_bit_untouched() {
    let dir = init();
    let root = dir.path();
    let path = root.join("script.sh");
    git(root, &["config", "core.filemode", "true"]);
    fs::write(&path, "base\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();

    let repo = Repository::open(root).unwrap();
    for (action, content) in [(HunkAction::Stage, "staged\n"), (HunkAction::Discard, "discard\n")] {
        fs::write(&path, content).unwrap();
        let change = find(&repo, "script.sh", Area::Working);
        let patch = repo.diff(&change).unwrap();
        let header = hunk_headers(&patch).next().unwrap();
        assert!(!repo.is_only_hunk_change(&change, &patch));
        repo.edit_hunk(&change, &patch, header, action).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "staged\n");
        assert_eq!(git(root, &["show", ":script.sh"]), b"staged\n");
        assert!(git(root, &["diff", "--cached", "--summary"]).is_empty());
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o111, 0o111);
    }
}

#[test]
fn stages_and_unstages_literal_paths_before_the_first_commit() {
    let dir = init();
    let repo = Repository::open(dir.path()).unwrap();
    assert!(!repo.has_changes().unwrap());
    let name = if cfg!(windows) { "项目 [1].txt" } else { "file*[.]\n.txt" };
    fs::write(dir.path().join(name), "first\n").unwrap();
    assert!(repo.has_changes().unwrap());
    let status = repo.status().unwrap();
    assert_eq!(status.branch, "main");
    assert!(status.commit_state() == CommitState::Empty);
    assert!(status.has_changes());
    assert_eq!(status.changes.len(), 1);
    let pending = status.pending_stats();
    assert_eq!(pending.title(), "1 unstaged file");
    assert_eq!(pending.staged, ChangeStats::default());
    let stats = Some(LineStats { additions: 1, deletions: 0 });
    assert_eq!(pending.unstaged, ChangeStats { files: 1, lines: stats });

    let untracked = find(&repo, name, Area::Untracked);
    assert_eq!(untracked.file.stats, stats);
    assert!(repo.diff(&untracked).unwrap().contains("+first"));
    assert!(repo.commit("  ").is_err());
    repo.change_index(&untracked).unwrap();
    assert!(repo.has_changes().unwrap());

    let staged = find(&repo, name, Area::Staged);
    assert_eq!(staged.action(), Some(IndexAction::Unstage));
    assert!(repo.diff(&staged).unwrap().contains("+first"));
    let status = repo.status().unwrap();
    assert_eq!(status.commit_state(), CommitState::Ready(1));
    let pending = status.pending_stats();
    assert_eq!(pending.title(), "1 staged file");
    assert_eq!(pending.staged, ChangeStats { files: 1, lines: stats });
    assert_eq!(pending.unstaged, ChangeStats::default());
    assert!(status.has_changes());
    repo.change_index(&staged).unwrap();
    assert_eq!(find(&repo, name, Area::Untracked).action(), Some(IndexAction::Stage));
    assert_eq!(fs::read_to_string(dir.path().join(name)).unwrap(), "first\n");
}

#[test]
fn commit_options_follow_head_index_and_message() {
    use CommitMode::{Amend, AmendNoVerify, NoVerify, Normal};
    use CommitState::{Conflicted, Empty, Ready};

    let modes = [Normal, Amend, NoVerify, AmendNoVerify];
    for (state, has_head, message, available) in [
        (Ready(1), true, "draft", [true; 4]),
        (Ready(1), true, "  ", [false, true, false, true]),
        (Ready(1), false, "draft", [true, false, true, false]),
        (Ready(1), false, "", [false; 4]),
        (Empty, true, "draft", [false, true, false, true]),
        (Empty, true, "", [false; 4]),
        (Conflicted, true, "draft", [false; 4]),
    ] {
        assert_eq!(
            modes.map(|mode| mode.allows(state, has_head, message)),
            available,
            "{state:?}, HEAD present: {has_head}, message: {message:?}"
        );
    }
}

#[test]
fn amends_with_the_previous_full_message_and_bypasses_hooks_only_on_request() {
    let dir = init();
    let root = dir.path();
    let repo = Repository::open(root).unwrap();
    let hook = root.join(".git/hooks/pre-commit");
    git(root, &["config", "core.hooksPath", ".git/hooks"]);
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    #[cfg(unix)]
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();

    let original = "Subject\n\nKeep the body.";
    let file = root.join("note.txt");
    fs::write(&file, "first\n").unwrap();
    git(root, &["add", "note.txt"]);
    assert!(repo.commit(original).is_err());
    repo.commit_with_mode(CommitMode::NoVerify, original).unwrap();
    let head = git(root, &["rev-parse", "HEAD"]);

    fs::write(&file, "amended\n").unwrap();
    git(root, &["add", "note.txt"]);
    fs::write(&file, "unstaged\n").unwrap();
    assert!(repo.commit_with_mode(CommitMode::Amend, "").is_err());
    assert_eq!(git(root, &["rev-parse", "HEAD"]), head);
    repo.commit_with_mode(CommitMode::AmendNoVerify, " \n").unwrap();
    assert_ne!(git(root, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(root, &["rev-list", "--count", "HEAD"]), b"1\n");
    assert_eq!(git(root, &["log", "-1", "--format=%B"]), b"Subject\n\nKeep the body.\n\n");
    assert_eq!(git(root, &["show", "HEAD:note.txt"]), b"amended\n");
    assert_eq!(fs::read(&file).unwrap(), b"unstaged\n");

    fs::remove_file(hook).unwrap();
    repo.commit_with_mode(CommitMode::Amend, "New subject").unwrap();
    assert_eq!(git(root, &["rev-list", "--count", "HEAD"]), b"1\n");
    assert_eq!(git(root, &["log", "-1", "--format=%B"]), b"New subject\n\n");
}

#[test]
fn commit_explains_rustfmt_hook_failures_and_keeps_plain_diagnostics() {
    let dir = init();
    let root = dir.path();
    let repo = Repository::open(root).unwrap();
    let hook = root.join(".git/hooks/pre-commit");
    git(root, &["config", "core.hooksPath", ".git/hooks"]);
    fs::write(root.join("note.txt"), "staged\n").unwrap();
    git(root, &["add", "note.txt"]);

    for (output, expected) in [
        (
            r"Diff in /tmp/explorer-fmt/src/main.rs:42:\n\033[31m- 原文\033(B\033[m\n\033[32m+ 新文\033(B\033[m\n",
            "Rust formatting check failed. Run cargo fmt, stage the formatting changes, and retry the commit.\n\nDiff in /tmp/explorer-fmt/src/main.rs:42:\n- 原文\n+ 新文",
        ),
        (r"\033[31mRejected by a different hook\033(B\033[m\n", "Rejected by a different hook"),
    ] {
        fs::write(&hook, format!("#!/bin/sh\nprintf '%b' '{output}'\nexit 1\n")).unwrap();
        #[cfg(unix)]
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(repo.commit("Attempt commit").unwrap_err().to_string(), expected);
    }
    assert_eq!(repo.head_id().unwrap(), None);
    assert_eq!(git(root, &["diff", "--cached", "--name-only"]), b"note.txt\n");
}

#[test]
fn counts_untracked_text_and_empty_files_but_not_binary_files() {
    let dir = init();
    let root = dir.path();
    let name = if cfg!(windows) { "-笔记.txt" } else { "-note\t.txt" };
    fs::write(root.join(name), "first\nsecond").unwrap();
    fs::write(root.join("empty"), []).unwrap();
    fs::write(root.join("binary"), b"\0not text\n").unwrap();
    fs::write(root.join("other"), "one line").unwrap();

    let repo = Repository::open(root).unwrap();
    let paths = repo.status_paths().unwrap();
    assert_eq!(paths.changes.len(), 4);
    assert!(paths.changes.iter().all(|change| change.file.stats.is_none()));
    let status = repo.status_stats(paths);
    assert_eq!(status.changes.len(), 4);
    assert_eq!(status.commit_state(), CommitState::Empty);
    let text_stats = Some(LineStats { additions: 2, deletions: 0 });
    for change in &status.changes {
        assert!(change.area == Area::Untracked);
        assert_eq!(
            change.file.stats,
            match change.file.path.to_str().unwrap() {
                path if path == name => text_stats,
                "empty" => Some(LineStats::default()),
                "other" => Some(LineStats { additions: 1, deletions: 0 }),
                "binary" => None,
                path => panic!("unexpected path: {path}"),
            }
        );
    }
    assert_eq!(
        status.pending_stats().unstaged,
        ChangeStats { files: 4, lines: Some(LineStats { additions: 3, deletions: 0 }) }
    );
}

#[test]
fn stages_and_unstages_a_batch_without_touching_unselected_paths() {
    let dir = init();
    let repo = Repository::open(dir.path()).unwrap();
    let literal = if cfg!(windows) { "字面 [a].txt" } else { "literal*[a]\n.txt" };
    let names = [literal, "-second.txt", "three", "four", "five"];
    for name in names.into_iter().chain(["unselected.txt"]) {
        fs::write(dir.path().join(name), "contents\n").unwrap();
    }

    let files = names.map(|name| find(&repo, name, Area::Untracked));
    repo.change_index_batch(&files).unwrap();
    fs::write(dir.path().join(names[1]), "unstaged edit\n").unwrap();
    let status = repo.status().unwrap();
    assert_eq!(status.commit_state(), CommitState::Ready(5));
    assert_eq!(status.pending_stats().title(), "5 staged files, 2 unstaged files");
    let staged = names.map(|name| find(&repo, name, Area::Staged));
    let unselected = find(&repo, "unselected.txt", Area::Untracked);
    assert!(repo.change_index_batch(&[staged[0].clone(), unselected]).is_err());
    repo.change_index_batch(&staged).unwrap();
    assert!(repo.status().unwrap().changes.iter().all(|change| change.area == Area::Untracked));
    assert_eq!(fs::read_to_string(dir.path().join(names[0])).unwrap(), "contents\n");
}

#[test]
fn shows_an_exact_rename_as_one_file_without_text_changes() {
    let dir = init();
    let root = dir.path();
    let old = if cfg!(windows) { "旧文件 [.].txt" } else { "?? old\t[.]\n.txt" };
    let new = "assets/-new.txt";
    fs::write(root.join(old), "original\n").unwrap();
    git(root, &["add", "--", old]);
    git(root, &["commit", "-m", "Add original file"]);
    fs::create_dir(root.join("assets")).unwrap();
    git(root, &["mv", "--", old, new]);

    let repo = Repository::open(root).unwrap();
    let status = repo.status().unwrap();
    assert_eq!(status.commit_state(), CommitState::Ready(1));
    let [rename] = status.changes.as_slice() else { panic!("expected one rename") };
    assert_eq!(rename.area, Area::Staged);
    assert_eq!(rename.file.code, 'R');
    assert_eq!(rename.file.old_path.as_deref(), Some(Path::new(old)));
    assert_eq!(rename.file.path, Path::new(new));
    assert_eq!(rename.file.stats, Some(LineStats::default()));
    let patch = repo.diff(rename).unwrap();
    assert!(patch.contains("similarity index 100%\nrename from "));
    assert!(patch.contains(&format!("\nrename to {new}\n")));
    assert!(!patch.contains("\n@@"));

    fs::write(root.join(new), "working edit\n").unwrap();
    let working = find(&repo, new, Area::Working);
    assert_eq!(working.file.code, 'M');
    assert_eq!(working.file.old_path, None);
    assert!(repo.diff(&working).unwrap().contains("-original\n+working edit"));
    assert_eq!(repo.diff(rename).unwrap(), patch);

    repo.commit("Move file").unwrap();
    let commits = repo.recent_commits().unwrap();
    assert_eq!(commits.len(), 2);
    assert!(repo.commit_files(&commits[0]).unwrap() == [rename.file.clone()]);
    let files = repo.compare_files(&commits[1], &commits[0]).unwrap();
    assert!(files == [rename.file.clone()]);
    let preview =
        repo.revision_preview_patch(Some(&commits[1]), &commits[0], &files[0], false).unwrap();
    assert!(preview == repo.commit_patch(&commits[0], Path::new(new)).unwrap());
    assert_eq!(repo.commit_diff(&commits[0], Path::new(new)).unwrap(), patch);
}

#[test]
fn rename_with_a_module_name_edit_preserves_the_diff() {
    let dir = init();
    let root = dir.path();
    let old = "dplyr.jl";
    let new = "TableAlgebra.jl";
    let source =
        "module dplyr\n\nusing Base.BinaryPlatforms: HostPlatform\nusing DataFrames\nend\n";
    fs::write(root.join(old), source).unwrap();
    git(root, &["add", old]);
    git(root, &["commit", "-m", "Add module"]);
    git(root, &["mv", old, new]);
    fs::write(root.join(new), source.replace("dplyr", "TableAlgebra")).unwrap();
    git(root, &["add", new]);

    let repo = Repository::open(root).unwrap();
    let status = repo.status().unwrap();
    let [rename] = status.changes.as_slice() else { panic!("expected one rename") };
    assert_eq!(rename.file.code, 'R');
    assert_eq!(rename.file.old_path.as_deref(), Some(Path::new(old)));
    assert_eq!(rename.file.path, Path::new(new));
    assert_eq!(rename.file.stats, Some(LineStats { additions: 1, deletions: 1 }));
    let patch = repo.diff(rename).unwrap();
    assert!(patch.contains("-module dplyr\n+module TableAlgebra\n"));

    repo.commit("Rename module").unwrap();
    let commit = &repo.recent_commits().unwrap()[0];
    assert!(repo.commit_files(commit).unwrap() == [rename.file.clone()]);
    assert_eq!(repo.commit_diff(commit, Path::new(new)).unwrap(), patch);
}

#[test]
fn stages_and_unstages_both_paths_of_a_rename() {
    let dir = init();
    let root = dir.path();
    fs::write(root.join("before"), "original\n").unwrap();
    git(root, &["add", "before"]);
    git(root, &["commit", "-m", "Add file"]);
    fs::rename(root.join("before"), root.join("after")).unwrap();
    git(root, &["add", "-N", "after"]);
    fs::write(root.join("unrelated"), "separate\n").unwrap();
    git(root, &["add", "unrelated"]);

    let repo = Repository::open(root).unwrap();
    let working = find(&repo, "after", Area::Working);
    assert_eq!(working.file.old_path.as_deref(), Some(Path::new("before")));
    repo.change_index(&working).unwrap();
    let staged = find(&repo, "after", Area::Staged);
    assert_eq!(working.file.old_path, staged.file.old_path);
    assert_eq!(repo.status().unwrap().commit_state(), CommitState::Ready(2));

    repo.change_index(&staged).unwrap();
    assert_eq!(repo.status().unwrap().commit_state(), CommitState::Ready(1));
    assert_eq!(find(&repo, "unrelated", Area::Staged).file.code, 'A');
    assert_eq!(find(&repo, "after", Area::Untracked).file.code, '?');
    assert_eq!(find(&repo, "before", Area::Working).file.code, 'D');
    assert_eq!(fs::read(root.join("after")).unwrap(), b"original\n");
}

#[test]
fn rename_does_not_include_sibling_changes_when_a_path_was_a_directory() {
    let dir = init();
    let root = dir.path();
    fs::create_dir(root.join("folder")).unwrap();
    fs::write(root.join("folder/old"), "original\n").unwrap();
    fs::write(root.join("folder/sibling"), "unrelated\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "Add files"]);
    fs::rename(root.join("folder/old"), root.join("moved")).unwrap();
    fs::remove_dir_all(root.join("folder")).unwrap();
    fs::rename(root.join("moved"), root.join("folder")).unwrap();
    git(root, &["add", "-A"]);

    let repo = Repository::open(root).unwrap();
    let rename = find(&repo, "folder", Area::Staged);
    let patch = repo.diff(&rename).unwrap();
    assert!(patch.contains("rename from folder/old\nrename to folder\n"));
    assert!(!patch.contains("folder/sibling"));
    let _ = repo.change_index(&rename);
    assert_eq!(find(&repo, "folder/sibling", Area::Staged).file.code, 'D');
}

#[test]
fn discards_only_selected_unstaged_tracked_changes() {
    let dir = init();
    let root = dir.path();
    let file = if cfg!(windows) { "字面 [a].txt" } else { "literal*\n.txt" };
    for name in [file, "deleted.txt", "untouched.txt", "replaced"] {
        fs::write(root.join(name), "original\n").unwrap();
    }
    git(root, &["add", "."]);
    let repo = Repository::open(root).unwrap();
    repo.commit("Initial commit").unwrap();
    fs::write(root.join(file), "staged\n").unwrap();
    repo.change_index(&find(&repo, file, Area::Working)).unwrap();
    fs::write(root.join(file), "unstaged\n").unwrap();
    fs::write(root.join("untouched.txt"), "keep this edit\n").unwrap();
    fs::remove_file(root.join("deleted.txt")).unwrap();
    fs::remove_file(root.join("replaced")).unwrap();
    fs::create_dir(root.join("replaced")).unwrap();
    fs::write(root.join("replaced/keep.txt"), "keep this file\n").unwrap();

    let working = find(&repo, file, Area::Working);
    let staged = find(&repo, file, Area::Staged);
    let untracked = find(&repo, "replaced/keep.txt", Area::Untracked);
    let replaced = find(&repo, "replaced", Area::Working);
    for rejected in [staged, untracked, replaced] {
        assert!(repo.prepare_discard(&[working.clone(), rejected]).is_err());
        assert_eq!(fs::read_to_string(root.join(file)).unwrap(), "unstaged\n");
    }

    let deleted = find(&repo, "deleted.txt", Area::Working);
    let trash = tempdir().unwrap();
    repo.prepare_discard(&[working.clone(), deleted])
        .unwrap()
        .apply(|path| Ok(fs::rename(path, trash.path().join(path.file_name().unwrap()))?))
        .unwrap();
    assert_eq!(fs::read(trash.path().join(file)).unwrap(), b"unstaged\n");
    assert_eq!(fs::read_to_string(root.join(file)).unwrap(), "staged\n");
    assert_eq!(fs::read_to_string(root.join("deleted.txt")).unwrap(), "original\n");
    assert!(repo.diff(&find(&repo, file, Area::Staged)).unwrap().contains("+staged"));
    assert_eq!(fs::read_to_string(root.join("untouched.txt")).unwrap(), "keep this edit\n");
    assert_eq!(fs::read_to_string(root.join("replaced/keep.txt")).unwrap(), "keep this file\n");
    assert!(repo.prepare_discard(&[working]).is_err());
}

#[test]
fn discard_refuses_the_entire_selection_after_an_editor_save() {
    let dir = init();
    let root = dir.path();
    for name in ["a", "b"] {
        fs::write(root.join(name), "base").unwrap();
    }
    git(root, &["add", "."]);
    let repo = Repository::open(root).unwrap();
    for name in ["a", "b"] {
        fs::write(root.join(name), "edit").unwrap();
    }
    let plan = repo
        .prepare_discard(&[find(&repo, "a", Area::Working), find(&repo, "b", Area::Working)])
        .unwrap();
    fs::write(root.join("b"), "save").unwrap();
    assert!(plan.apply(|_| panic!("no file should be moved")).is_err());
    assert_eq!(fs::read(root.join("a")).unwrap(), b"edit");
    assert_eq!(fs::read(root.join("b")).unwrap(), b"save");
}

#[test]
fn discard_stops_before_a_later_file_saved_during_the_batch() {
    let dir = init();
    let root = dir.path();
    for name in ["a", "b"] {
        fs::write(root.join(name), "base").unwrap();
    }
    git(root, &["add", "."]);
    let repo = Repository::open(root).unwrap();
    for name in ["a", "b"] {
        fs::write(root.join(name), "edit").unwrap();
    }
    let plan = repo
        .prepare_discard(&[find(&repo, "a", Area::Working), find(&repo, "b", Area::Working)])
        .unwrap();
    let result = plan.apply(|path| {
        assert!(path.ends_with("a"));
        fs::rename(path, root.join("saved"))?;
        Ok(fs::write(root.join("b"), "new save")?)
    });
    assert!(result.is_err());
    assert_eq!(fs::read(root.join("a")).unwrap(), b"base");
    assert_eq!(fs::read(root.join("b")).unwrap(), b"new save");
}

#[test]
fn discard_restores_a_tracked_file_outside_the_sparse_checkout() {
    let dir = init();
    let root = dir.path();
    for name in ["inside", "outside"] {
        fs::create_dir(root.join(name)).unwrap();
        fs::write(root.join(name).join("a"), "base").unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    git(root, &["sparse-checkout", "set", "inside"]);
    fs::create_dir_all(root.join("outside")).unwrap();
    let file = root.join("outside/a");
    fs::write(&file, "edit").unwrap();

    let repo = Repository::open(root).unwrap();
    let plan = repo.prepare_discard(&[find(&repo, "outside/a", Area::Working)]).unwrap();
    let saved = root.join("saved");
    plan.apply(|path| Ok(fs::rename(path, &saved)?)).unwrap();
    assert_eq!(fs::read(file).unwrap(), b"base");
    assert_eq!(fs::read(saved).unwrap(), b"edit");
}

#[test]
fn discard_preserves_a_recreated_file_and_stops_if_trash_fails() {
    let dir = init();
    let root = dir.path();
    let file = root.join("a");
    fs::write(&file, "base").unwrap();
    git(root, &["add", "a"]);
    let repo = Repository::open(root).unwrap();
    fs::remove_file(&file).unwrap();
    let plan = repo.prepare_discard(&[find(&repo, "a", Area::Working)]).unwrap();
    fs::write(&file, "new save").unwrap();
    assert!(plan.apply(|_| panic!("recreated file should not be trashed")).is_err());
    let plan = repo.prepare_discard(&[find(&repo, "a", Area::Working)]).unwrap();
    assert!(plan.apply(|_| anyhow::bail!("Trash unavailable")).is_err());
    assert_eq!(fs::read(file).unwrap(), b"new save");
}

#[cfg(unix)]
#[test]
fn discard_does_not_follow_a_replaced_parent_into_another_directory() {
    let dir = init();
    let root = dir.path();
    let outside = tempdir().unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("sub/a"), "base").unwrap();
    git(root, &["add", "sub/a"]);
    fs::write(root.join("sub/a"), "edit").unwrap();
    let repo = Repository::open(root).unwrap();
    let plan = repo.prepare_discard(&[find(&repo, "sub/a", Area::Working)]).unwrap();
    fs::rename(root.join("sub"), outside.path().join("sub")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("sub"), root.join("sub")).unwrap();
    assert!(plan.apply(|_| panic!("must not trash the symlink target")).is_err());
    assert_eq!(fs::read(outside.path().join("sub/a")).unwrap(), b"edit");
}

#[test]
fn discard_never_overwrites_a_save_during_checkout() {
    let dir = init();
    let root = dir.path();
    let path = root.join("a");
    fs::write(&path, "base").unwrap();
    git(root, &["add", "a"]);
    fs::write(&path, "edit").unwrap();
    let repo = Repository::open(root).unwrap();
    let plan = repo.prepare_discard(&[find(&repo, "a", Area::Working)]).unwrap();
    let backup = root.join("saved");
    let result = plan.apply(|path| {
        fs::rename(path, &backup)?;
        Ok(fs::write(path, "new save")?)
    });
    assert!(result.is_err());
    assert_eq!(fs::read(path).unwrap(), b"new save");
    assert_eq!(fs::read(backup).unwrap(), b"edit");
    assert_eq!(git(root, &["show", ":a"]), b"base");
}

#[test]
fn deletes_only_selected_untracked_files_and_symlinks() {
    let dir = init();
    let root = dir.path();
    let trash = tempdir().unwrap();
    let name = if cfg!(windows) { "-字面 [a].txt" } else { "-literal*[a]\n.txt" };
    fs::write(root.join(".gitignore"), "ignored\n").unwrap();
    git(root, &["add", ".gitignore"]);
    for file in [name, "remaining", "ignored", "stale"] {
        fs::write(root.join(file), "keep contents\n").unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink("remaining", root.join("link")).unwrap();

    let repo = Repository::open(root).unwrap();
    let selected = [
        find(&repo, name, Area::Untracked),
        #[cfg(unix)]
        find(&repo, "link", Area::Untracked),
    ];
    let stale = find(&repo, "stale", Area::Untracked);
    repo.change_index(&stale).unwrap();
    let move_to_trash = |path: &Path| {
        fs::rename(path, trash.path().join(path.file_name().unwrap()))?;
        Ok(())
    };

    assert!(repo.delete_untracked(&[selected[0].clone(), stale], move_to_trash).is_err());
    assert!(root.join(name).exists());
    assert!(root.join("stale").exists());
    repo.delete_untracked(&selected, move_to_trash).unwrap();

    assert!(!root.join(name).exists());
    assert_eq!(fs::read(trash.path().join(name)).unwrap(), b"keep contents\n");
    #[cfg(unix)]
    {
        assert!(!root.join("link").exists());
        assert_eq!(fs::read_link(trash.path().join("link")).unwrap(), Path::new("remaining"));
    }
    assert_eq!(fs::read(root.join("remaining")).unwrap(), b"keep contents\n");
    assert!(root.join("ignored").exists());
    assert!(root.join(".gitignore").exists());
}

#[test]
fn separates_index_and_worktree_and_commits_only_staged_changes() {
    let dir = init();
    let path = dir.path().join("note.txt");
    fs::write(&path, "original\n").unwrap();
    let repo = Repository::open(dir.path()).unwrap();
    repo.change_index(&find(&repo, "note.txt", Area::Untracked)).unwrap();
    repo.commit("Initial commit").unwrap();
    let status = repo.status().unwrap();
    assert!(!status.has_changes());
    let pending = status.pending_stats();
    assert_eq!(pending, PendingStats::default());
    assert_eq!(pending.title(), "No changes");

    fs::write(&path, "staged\n").unwrap();
    assert!(repo.status().unwrap().has_changes());
    repo.change_index(&find(&repo, "note.txt", Area::Working)).unwrap();
    fs::write(&path, "working\n").unwrap();

    let staged = find(&repo, "note.txt", Area::Staged);
    let working = find(&repo, "note.txt", Area::Working);
    let replacement = Some(LineStats { additions: 1, deletions: 1 });
    assert_eq!(staged.file.stats, replacement);
    assert_eq!(working.file.stats, replacement);
    let untracked = dir.path().join("new.txt");
    fs::write(&untracked, "first\nsecond\n").unwrap();
    let status = repo.status().unwrap();
    let groups: Vec<_> = status.groups().collect();
    assert_eq!(
        groups
            .iter()
            .map(|group| (group.area, group.indices.len(), group.lines))
            .collect::<Vec<_>>(),
        [
            (Area::Working, 1, replacement),
            (Area::Untracked, 1, Some(LineStats { additions: 2, deletions: 0 })),
            (Area::Staged, 1, replacement),
        ]
    );
    let stats = status.pending_stats();
    assert_eq!(stats.staged, ChangeStats { files: 1, lines: replacement });
    assert_eq!(
        stats.unstaged,
        ChangeStats { files: 2, lines: Some(LineStats { additions: 3, deletions: 1 }) }
    );
    assert_eq!(
        stats.total,
        ChangeStats { files: 2, lines: Some(LineStats { additions: 4, deletions: 2 }) }
    );
    fs::remove_file(untracked).unwrap();
    assert!(repo.diff(&staged).unwrap().contains("-original\n+staged"));
    assert!(repo.diff(&working).unwrap().contains("-staged\n+working"));

    repo.change_index(&staged).unwrap();
    assert_eq!(repo.status().unwrap().changes.len(), 1);
    assert_eq!(fs::read_to_string(&path).unwrap(), "working\n");
    repo.change_index(&find(&repo, "note.txt", Area::Working)).unwrap();
    fs::write(&path, "another edit\n").unwrap();
    repo.commit("Follow-up").unwrap();

    let changes = repo.status().unwrap().changes;
    assert_eq!(changes.len(), 1);
    assert!(repo.diff(&changes[0]).unwrap().contains("-working\n+another edit"));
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

    let result = Command::new("git").current_dir(root).args(["merge", "side"]).output().unwrap();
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
fn counts_unique_commits_from_branches_tags_and_detached_head() {
    let dir = init();
    let root = dir.path();
    let repo = Repository::open(root).unwrap();
    assert_eq!(repo.commit_count().unwrap(), 0);

    git(root, &["commit", "--allow-empty", "-m", "base"]);
    for reference in ["refs/heads/other", "refs/remotes/origin/main"] {
        git(root, &["update-ref", reference, "HEAD"]);
    }
    assert_eq!(repo.commit_count().unwrap(), 1);

    git(root, &["switch", "--detach", "main"]);
    git(root, &["commit", "--allow-empty", "-m", "remote"]);
    git(root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(root, &["switch", "--detach", "main"]);
    git(root, &["commit", "--allow-empty", "-m", "tagged"]);
    git(root, &["tag", "v1"]);
    git(root, &["switch", "--detach", "main"]);
    git(root, &["commit", "--allow-empty", "-m", "detached"]);
    assert_eq!(repo.commit_count().unwrap(), 4);
}

#[test]
fn browses_recent_commits_and_file_diffs_in_a_clean_repository() {
    let dir = init();
    let repo = Repository::open(dir.path()).unwrap();
    let empty = repo.recent_commits().unwrap();
    assert!(empty.is_empty());
    let graph = HistoryGraph::new(&empty, None);
    assert_eq!(graph.rows.len(), 1);
    assert!(graph.rows[0].outgoing.is_empty());

    let path = Path::new("a file.txt");
    fs::write(dir.path().join(path), "one\n").unwrap();
    git(dir.path(), &["add", "--", "a file.txt"]);
    repo.commit("Initial commit").unwrap();
    fs::write(dir.path().join(path), "two\n").unwrap();
    git(dir.path(), &["add", "--", "a file.txt"]);
    let body = "更新内容：\n- Replace the first line.\n\n    two";
    repo.commit(&format!("Update the file\n\n{body}")).unwrap();

    let commits = repo.recent_commits().unwrap();
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].subject, "Update the file");
    assert_eq!(commits[0].body, body);
    assert!(commits[1].body.is_empty());
    assert_eq!(commits[0].author, "GitUI Test");
    assert_eq!(commits[0].author_email, "test@example.com");
    assert_eq!(commits[0].parents, [commits[1].id()]);
    assert!(commits[1].parents.is_empty());
    let head = Some(commits[0].id());
    let graph = HistoryGraph::new(&commits, head);
    assert_eq!(graph.lanes, 1);
    assert_eq!(graph.rows[0].outgoing, [0]);
    assert_eq!(graph.rows[1].incoming, [0]);
    assert_eq!(graph.rows[1].outgoing, [0]);
    assert_eq!(graph.rows[2].incoming, [0]);
    assert!(graph.rows[2].outgoing.is_empty());
    assert_eq!(HistoryGraph::new(&commits[..1], head).rows[1].outgoing, [0]);
    assert!(HistoryGraph::new(&commits[..1], Some(commits[1].id())).rows[0].outgoing.is_empty());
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
    assert_eq!(files[0].stats, Some(LineStats { additions: 1, deletions: 1 }));
    assert!(repo.commit_diff(&commits[0], path).unwrap().contains("-one\n+two"));
    assert_eq!(commits[1].files[0].path, path);
    assert!(repo.commit_diff(&commits[1], path).unwrap().contains("+one"));
    assert!(repo.status().unwrap().changes.is_empty());
}

#[test]
fn comparison_uses_snapshots_and_omits_reverted_changes() {
    let dir = init();
    let root = dir.path();
    let repo = Repository::open(root).unwrap();
    for (text, other) in [("old", "same"), ("middle", "temporary"), ("new", "same")] {
        fs::write(root.join("a.txt"), format!("{text}\n")).unwrap();
        fs::write(root.join("b.txt"), other).unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-m", text]);
    }
    fs::write(root.join("a.txt"), "uncommitted\n").unwrap();
    let commits = repo.recent_commits().unwrap();
    let (base, head) = (&commits[2], &commits[0]);
    assert!(repo.compare_files(base, base).unwrap().is_empty());
    let files = repo.compare_files(base, head).unwrap();
    let [file] = files.as_slice() else { panic!("expected one net change") };
    assert_eq!(file.path, Path::new("a.txt"));
    assert_eq!(file.code, 'M');
    assert_eq!(file.stats, Some(LineStats { additions: 1, deletions: 1 }));
    let patch = repo.revision_preview_patch(Some(base), head, file, false).unwrap();
    let lines: Vec<_> = patch.lines().filter(|l| l.old.is_some() || l.new.is_some()).collect();
    assert_eq!(lines.len(), 2);
    assert_eq!((lines[0].text, lines[1].text), ("old", "new"));
}

#[test]
fn history_graph_joins_branches_only_at_their_common_parent() {
    let dir = init();
    let root = dir.path();
    git(root, &["commit", "--allow-empty", "-m", "Root"]);
    git(root, &["switch", "-c", "side"]);
    git(root, &["commit", "--allow-empty", "-m", "Side"]);
    git(root, &["switch", "main"]);
    git(root, &["commit", "--allow-empty", "-m", "Main"]);
    git(root, &["merge", "--no-ff", "-m", "Merge", "side"]);

    let commits = Repository::open(root).unwrap().recent_commits().unwrap();
    assert_eq!(commits.first().unwrap().subject, "Merge");
    assert_eq!(commits.last().unwrap().subject, "Root");
    let graph = HistoryGraph::new(&commits, Some(commits[0].id()));
    let row = |subject| {
        let index = commits.iter().position(|commit| commit.subject == subject).unwrap();
        &graph.rows[index + 1]
    };
    assert_eq!(graph.lanes, 2);
    assert_eq!(row("Merge").outgoing, [0, 1]);
    assert_eq!(row("Main").node, 0);
    assert_eq!(row("Main").through, [1]);
    assert_eq!(row("Side").node, 1);
    assert_eq!(row("Side").through, [0]);
    assert_eq!(row("Root").incoming, [0, 1]);
    assert!(row("Root").outgoing.is_empty());
    assert_eq!(graph.rows[0].rightmost_lane(), 0);
    for subject in ["Merge", "Main", "Side", "Root"] {
        assert_eq!(row(subject).rightmost_lane(), 1, "{subject}");
    }
}

#[test]
fn history_graph_keeps_local_and_remote_branches_connected_to_head() {
    let dir = init();
    let root = dir.path();
    git(root, &["commit", "--allow-empty", "-m", "Head"]);
    for tip in 1..=8 {
        let branch = format!("tip-{tip}");
        git(root, &["switch", "-c", &branch, "main"]);
        git(root, &["commit", "--allow-empty", "-m", &branch]);
    }
    git(root, &["switch", "main"]);
    git(root, &["update-ref", "refs/remotes/origin/tip-8", "tip-8"]);
    git(root, &["branch", "-D", "tip-8"]);

    let (commits, head) = Repository::open(root).unwrap().branch_history().unwrap();
    let graph = HistoryGraph::new(&commits, head.as_deref());
    assert_eq!(commits.len(), 9);
    assert_eq!(graph.head, Some(8));
    assert_eq!(commits[8].subject, "Head");
    assert_eq!(graph.rows[0].outgoing, [0]);
    for row in &graph.rows[1..9] {
        assert!(row.through.contains(&0));
        assert_ne!(row.node, 0);
    }
    assert_eq!(graph.lanes, 9);
    assert_eq!(graph.rows[9].incoming, (0..9).collect::<Vec<_>>());
    assert!(graph.rows[9].outgoing.is_empty());
}

#[test]
fn history_retains_empty_commits_and_counts_deleted_text_and_binary_files() {
    let dir = init();
    let root = dir.path();
    let name = if cfg!(windows) { "历史文件.txt" } else { "a\tfile\n.txt" };
    fs::write(root.join(name), "one\ntwo\n").unwrap();
    fs::write(root.join("binary"), b"\0\x01").unwrap();
    git(root, &["add", "--", name, "binary"]);
    git(root, &["commit", "-m", "Add files"]);
    git(root, &["branch", "before-delete"]);
    git(root, &["rm", "--", name, "binary"]);
    git(root, &["commit", "-m", "Delete files"]);
    git(root, &["commit", "--allow-empty", "--allow-empty-message", "-m", ""]);
    git(root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(root, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);

    let repo = Repository::open(root).unwrap();
    let commits = repo.recent_commits().unwrap();
    assert_eq!(commits.len(), 3);
    assert!(commits[0].subject.is_empty() && commits[0].files.is_empty());
    let files = repo.commit_files(&commits[1]).unwrap();
    assert_eq!(files.len(), 2);
    assert!(files.iter().all(|file| file.code == 'D'));
    let stats = |path| files.iter().find(|file| file.path == Path::new(path)).unwrap().stats;
    assert_eq!(stats(name), Some(LineStats { additions: 0, deletions: 2 }));
    assert_eq!(stats("binary"), None);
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
    assert_eq!(repo.author_identity().unwrap(), "GitUI Test <test@example.com>");
    git(dir.path(), &["config", "author.name", "Personal Author"]);
    git(dir.path(), &["config", "author.email", "author@example.com"]);
    assert_eq!(repo.author_identity().unwrap(), "Personal Author <author@example.com>");
    git(dir.path(), &["config", "--unset", "author.name"]);
    git(dir.path(), &["config", "--unset", "author.email"]);
    assert_eq!(repo.author_identity().unwrap(), "GitUI Test <test@example.com>");
}

fn repository_with_remote() -> (TempDir, TempDir) {
    let local = init();
    let remote = tempdir().unwrap();
    git(remote.path(), &["init", "--bare", "-b", "main"]);
    git(local.path(), &["remote", "add", "origin", remote.path().to_str().unwrap()]);
    git(local.path(), &["commit", "--allow-empty", "-m", "Initial"]);
    git(local.path(), &["push", "-u", "origin", "main"]);
    (local, remote)
}

fn tracking_clone(remote: &Path) -> TempDir {
    let clone = init();
    git(clone.path(), &["remote", "add", "origin", remote.to_str().unwrap()]);
    git(clone.path(), &["fetch", "origin"]);
    git(clone.path(), &["switch", "-c", "topic", "--track", "origin/main"]);
    clone
}

#[test]
fn fetches_pulls_and_pushes_only_the_tracked_branch() {
    let (source, remote) = repository_with_remote();
    let target = tracking_clone(remote.path());
    let repo = Repository::open(target.path()).unwrap();
    let tracking = repo.sync_targets().unwrap();
    for action in [SyncAction::Fetch, SyncAction::Pull, SyncAction::Push] {
        assert!(tracking.allows(action));
    }
    assert_eq!(tracking.upstream_label().as_deref(), Some("origin/main"));

    git(source.path(), &["commit", "--allow-empty", "-m", "Remote update"]);
    git(source.path(), &["push", "origin", "main"]);
    repo.sync(SyncAction::Fetch, &tracking).unwrap();
    assert_eq!(repo.recent_commits().unwrap()[0].subject, "Initial");
    git(target.path(), &["config", "pull.squash", "true"]);
    repo.sync(SyncAction::Pull, &tracking).unwrap();
    assert_eq!(repo.recent_commits().unwrap()[0].subject, "Remote update");

    git(target.path(), &["commit", "--allow-empty", "-m", "Local update"]);
    git(target.path(), &["-c", "tag.gpgSign=false", "tag", "-a", "local-tag", "-m", "Do not send"]);
    git(target.path(), &["config", "push.followTags", "true"]);
    repo.sync(SyncAction::Push, &tracking).unwrap();
    let witness = tracking_clone(remote.path());
    let witness = Repository::open(witness.path()).unwrap();
    assert_eq!(witness.recent_commits().unwrap()[0].subject, "Local update");
    assert!(witness.locations().unwrap()[2].refs.is_empty());
}

#[test]
fn pushes_only_the_selected_tag_to_the_selected_remote_without_an_upstream() {
    let (source, origin) = repository_with_remote();
    let path = source.path();
    let backup = tempdir().unwrap();
    git(backup.path(), &["init", "--bare", "-b", "main"]);
    git(path, &["remote", "add", "backup", backup.path().to_str().unwrap()]);
    git(path, &["switch", "--detach"]);
    git(path, &["-c", "tag.gpgSign=false", "tag", "v1"]);
    git(path, &["-c", "tag.gpgSign=false", "tag", "-a", "other", "-m", "Do not send"]);
    git(path, &["config", "push.followTags", "true"]);
    let repo = Repository::open(path).unwrap();
    let targets = repo.sync_targets().unwrap();
    assert_eq!(targets.remotes(), ["backup", "origin"]);
    assert!(!targets.allows(SyncAction::Push));
    assert!(repo.push_tag("v1", "missing").is_err());
    assert!(repo.push_tag("*", "backup").is_err());

    repo.push_tag("v1", "backup").unwrap();
    let refs = ["for-each-ref", "--format=%(refname)"];
    assert_eq!(git(origin.path(), &refs), b"refs/heads/main\n");
    assert_eq!(git(backup.path(), &refs), b"refs/tags/v1\n");
    let tag = ["rev-parse", "refs/tags/v1"];
    let pushed = git(backup.path(), &tag);
    assert_eq!(pushed, git(path, &tag));

    git(path, &["commit", "--allow-empty", "-m", "Another commit"]);
    git(path, &["-c", "tag.gpgSign=false", "tag", "-f", "v1"]);
    assert!(repo.push_tag("v1", "backup").is_err());
    assert_eq!(git(backup.path(), &tag), pushed);
}

#[test]
fn tag_menu_shows_only_actions_available_in_the_current_repository() {
    use TagAction::{Checkout, Copy, CreateBranch, Delete, DeleteRemote, Push};

    let remotes = ["origin".to_owned()];
    assert_eq!(TagAction::menu(&[]), [CreateBranch, Checkout, Delete, Copy]);
    assert_eq!(
        TagAction::menu(&remotes),
        [
            CreateBranch,
            Checkout,
            Delete,
            Push("origin".into()),
            Copy,
            DeleteRemote("origin".into())
        ]
    );
}

#[test]
fn tag_actions_use_the_selected_object_and_refuse_stale_deletions() {
    let (source, remote) = repository_with_remote();
    let path = source.path();
    let remote = remote.path();
    let reference = "refs/tags/v1";
    let initial = git(path, &["rev-parse", "HEAD"]);
    let initial_id = std::str::from_utf8(&initial).unwrap().trim();
    git(path, &["-c", "tag.gpgSign=false", "tag", "-a", "v1", "-m", "Release"]);
    let object = git(path, &["rev-parse", reference]);
    let object_id = std::str::from_utf8(&object).unwrap().trim();
    git(path, &["commit", "--allow-empty", "-m", "New HEAD"]);

    let repo = Repository::open(path).unwrap();
    let locations = repo.locations().unwrap();
    let tag = RefGroup::find_tag(&locations, "v1").unwrap();
    repo.act_on_tag(TagAction::CreateBranch, tag, "release").unwrap();
    assert_eq!(git(path, &["rev-parse", "refs/heads/release"]), initial);
    repo.act_on_tag(TagAction::Checkout, tag, "").unwrap();
    assert!(git(path, &["branch", "--show-current"]).is_empty());
    assert_eq!(git(path, &["rev-parse", "HEAD"]), initial);

    repo.act_on_tag(TagAction::Push("origin".into()), tag, "").unwrap();
    assert_eq!(git(remote, &["rev-parse", reference]), object);
    let delete_remote = || repo.act_on_tag(TagAction::DeleteRemote("origin".into()), tag, "");
    git(remote, &["update-ref", reference, initial_id]);
    assert!(delete_remote().is_err());
    assert_eq!(git(remote, &["rev-parse", reference]), initial);
    git(remote, &["update-ref", reference, object_id]);
    delete_remote().unwrap();
    assert!(git(remote, &["tag", "--list"]).is_empty());
    assert_eq!(git(path, &["rev-parse", reference]), object);

    git(path, &["update-ref", reference, initial_id]);
    assert!(repo.act_on_tag(TagAction::Delete, tag, "").is_err());
    assert_eq!(git(path, &["rev-parse", reference]), initial);
    let locations = repo.locations().unwrap();
    repo.act_on_tag(TagAction::Delete, RefGroup::find_tag(&locations, "v1").unwrap(), "").unwrap();
    assert!(git(path, &["tag", "--list"]).is_empty());
}

#[test]
fn sync_rejects_diverged_histories_and_stale_upstreams() {
    let (source, remote) = repository_with_remote();
    let clone = tracking_clone(remote.path());
    let repo = Repository::open(clone.path()).unwrap();
    let tracking = repo.sync_targets().unwrap();
    git(source.path(), &["commit", "--allow-empty", "-m", "Remote update"]);
    git(source.path(), &["push", "origin", "main"]);
    git(clone.path(), &["commit", "--allow-empty", "-m", "Local update"]);
    git(clone.path(), &["config", "pull.rebase", "true"]);
    assert!(repo.sync(SyncAction::Pull, &tracking).is_err());
    assert!(repo.sync(SyncAction::Push, &tracking).is_err());
    assert_eq!(repo.recent_commits().unwrap()[0].subject, "Local update");
    git(clone.path(), &["switch", "-c", "other", "--track", "origin/main"]);
    assert!(
        repo.sync(SyncAction::Push, &tracking)
            .unwrap_err()
            .to_string()
            .contains("upstream changed")
    );
}

#[test]
fn lease_refuses_an_unfetched_remote_update_and_force_overwrites_only_the_upstream() {
    let (source, remote) = repository_with_remote();
    let clone = tracking_clone(remote.path());
    let repo = Repository::open(clone.path()).unwrap();
    let targets = repo.sync_targets().unwrap();
    git(source.path(), &["push", "origin", "main:keep"]);
    let keep = git(remote.path(), &["rev-parse", "refs/heads/keep"]);
    git(source.path(), &["commit", "--allow-empty", "-m", "Remote update"]);
    git(source.path(), &["push", "origin", "main"]);
    let remote_tip = || git(remote.path(), &["rev-parse", "refs/heads/main"]);
    let remote_before = remote_tip();
    git(clone.path(), &["commit", "--allow-empty", "-m", "Rewrite"]);

    assert!(repo.sync(SyncAction::ForcePushWithLease, &targets).is_err());
    assert_eq!(remote_tip(), remote_before);
    repo.sync(SyncAction::Fetch, &targets).unwrap();
    repo.sync(SyncAction::ForcePushWithLease, &targets).unwrap();
    assert_eq!(remote_tip(), git(clone.path(), &["rev-parse", "HEAD"]));

    git(
        remote.path(),
        &["update-ref", "refs/heads/main", String::from_utf8_lossy(&remote_before).trim()],
    );
    assert!(repo.sync(SyncAction::ForcePushWithLease, &targets).is_err());
    repo.sync(SyncAction::ForcePush, &targets).unwrap();
    assert_eq!(remote_tip(), git(clone.path(), &["rev-parse", "HEAD"]));
    assert_eq!(git(remote.path(), &["rev-parse", "refs/heads/keep"]), keep);
}

#[test]
fn push_no_verify_bypasses_only_the_local_pre_push_hook() {
    let (local, remote) = repository_with_remote();
    let repo = Repository::open(local.path()).unwrap();
    let targets = repo.sync_targets().unwrap();
    let hooks = tempdir().unwrap();
    git(local.path(), &["config", "core.hooksPath", hooks.path().to_str().unwrap()]);
    let hook = hooks.path().join("pre-push");
    fs::write(&hook, "#!/bin/sh\necho 'Pre-push rejected' >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let remote_tip = || git(remote.path(), &["rev-parse", "refs/heads/main"]);
    let remote_before = remote_tip();
    git(local.path(), &["commit", "--allow-empty", "-m", "Update"]);

    for action in [SyncAction::Push, SyncAction::ForcePush, SyncAction::ForcePushWithLease] {
        assert!(repo.sync(action, &targets).unwrap_err().to_string().contains("Pre-push rejected"));
    }
    assert_eq!(remote_tip(), remote_before);
    repo.sync(SyncAction::PushNoVerify, &targets).unwrap();
    assert_eq!(remote_tip(), git(local.path(), &["rev-parse", "HEAD"]));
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
    for action in [
        SyncAction::Pull,
        SyncAction::Push,
        SyncAction::ForcePush,
        SyncAction::ForcePushWithLease,
        SyncAction::PushNoVerify,
    ] {
        assert!(!targets.allows(action));
        assert!(repo.sync(action, &targets).is_err());
    }
}

#[test]
fn rejects_non_repositories() {
    let dir = tempdir().unwrap();
    assert!(Repository::open(dir.path()).is_err());
}
