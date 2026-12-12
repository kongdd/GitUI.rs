use std::{fs, path::Path};

use gitui_rs::git::history::{HistoryOperation, can_stage_commit_file};

use super::Repo;

#[test]
fn moves_only_the_clicked_file_and_keeps_existing_staged_and_unstaged_edits() {
    let test = Repo::new();
    let base = test.commit("edit.txt", "base\n", "base");
    test.write("edit.txt", "committed\n");
    test.write("keep.txt", "also committed\n");
    test.git(&["add", "--all"]);
    test.git(&["commit", "-m", "two files", "-m", "keep this body"]);
    let head = test.git(&["rev-parse", "HEAD"]);
    let log = ["show", "-s", "--format=%an%n%ae%n%aI%n%B", "HEAD"];
    let metadata = test.git(&log);

    test.write("edit.txt", "already staged\n");
    test.write("staged.txt", "staged elsewhere\n");
    test.git(&["add", "edit.txt", "staged.txt"]);
    test.write("edit.txt", "unstaged\n");
    test.write("keep.txt", "also unstaged\n");
    let index_file = test.repo.root().join(".git/index");
    let index = fs::read(&index_file).unwrap();

    test.repo.stage_commit_file(&head, "main", Path::new("edit.txt")).unwrap();

    assert_eq!(fs::read(index_file).unwrap(), index);
    assert_ne!(test.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(test.git(&["rev-parse", "HEAD^"]), base);
    assert_eq!(test.git(&log), metadata);
    assert_eq!(test.git(&["diff-tree", "--no-commit-id", "--name-only", "-r", "HEAD"]), "keep.txt");
    assert_eq!(test.git(&["show", "HEAD:edit.txt"]), "base");
    assert_eq!(test.git(&["show", ":edit.txt"]), "already staged");
    assert_eq!(test.git(&["diff", "--cached", "--name-only"]), "edit.txt\nstaged.txt");
    assert_eq!(test.git(&["diff", "--name-only"]), "edit.txt\nkeep.txt");
}

#[test]
fn moves_both_paths_of_a_rename_with_literal_filenames() {
    let test = Repo::new();
    let base = test.commit("[old].txt", "original\n", "base");
    test.git(&["mv", "[old].txt", "[new].txt"]);
    test.git(&["commit", "-m", "rename"]);
    let head = test.git(&["rev-parse", "HEAD"]);

    test.repo.stage_commit_file(&head, "main", Path::new("[new].txt")).unwrap();

    assert_eq!(test.git(&["rev-parse", "HEAD^"]), base);
    assert_eq!(test.git(&["diff", "HEAD^", "HEAD"]), "");
    assert_eq!(
        test.git(&["diff", "--cached", "--name-status", "-M"]),
        "R100\t[old].txt\t[new].txt"
    );
    assert_eq!(test.git(&["diff", "--name-only"]), "");
}

#[test]
fn moves_a_deletion_to_staged_without_recreating_the_file() {
    let test = Repo::new();
    test.commit("removed", "original", "base");
    test.git(&["rm", "removed"]);
    test.git(&["commit", "-m", "delete"]);
    let head = test.git(&["rev-parse", "HEAD"]);

    test.repo.stage_commit_file(&head, "main", Path::new("removed")).unwrap();

    assert_eq!(test.git(&["show", "HEAD:removed"]), "original");
    assert_eq!(test.git(&["diff", "--cached", "--name-status"]), "D\tremoved");
    assert!(!test.repo.root().join("removed").exists());
}

#[test]
fn refuses_to_restore_a_file_if_it_would_remove_another_committed_path() {
    let test = Repo::new();
    fs::create_dir(test.repo.root().join("dir")).unwrap();
    test.commit("dir/old", "base", "base");
    test.git(&["rm", "dir/old"]);
    let head = test.commit("dir", "replacement", "replace directory with file");

    assert!(test.repo.stage_commit_file(&head, "main", Path::new("dir/old")).is_err());
    assert_eq!(test.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(test.git(&["status", "--porcelain"]), "");
}

#[test]
fn menu_only_shows_on_the_single_parent_head_of_a_local_branch() {
    let test = Repo::new();
    let root = test.commit("root", "root", "root");
    let head = test.commit("tip", "tip", "tip");
    let root = test.repo.commit_summary(&root).unwrap();
    let tip = test.repo.commit_summary(&head).unwrap();
    let status = test.repo.status().unwrap();
    let shows = |commit, head, operation| can_stage_commit_file(commit, head, &status, operation);
    assert!(shows(Some(&tip), Some(&head), None));
    assert!(!shows(None, Some(&head), None));
    assert!(!shows(Some(&root), Some(root.id()), None));
    assert!(!shows(Some(&tip), Some(root.id()), None));
    assert!(!shows(Some(&tip), Some(&head), Some(HistoryOperation::Rebase)));

    test.git(&["switch", "--detach", "HEAD"]);
    assert!(!can_stage_commit_file(Some(&tip), Some(&head), &test.repo.status().unwrap(), None,));

    test.git(&["switch", "-c", "side"]);
    test.commit("side", "side", "side");
    test.git(&["switch", "main"]);
    test.git(&["merge", "--no-ff", "--no-edit", "side"]);
    let merge = test.repo.head_summary().unwrap().unwrap();
    assert!(!shows(Some(&merge), Some(merge.id()), None));
}

#[test]
fn refuses_a_stale_target_or_an_in_progress_operation() {
    let test = Repo::new();
    let base = test.commit("base", "base", "base");
    let head = test.commit("tip", "tip", "tip");
    let stage = |id, branch| test.repo.stage_commit_file(id, branch, Path::new("tip"));
    assert!(stage(&base, "main").is_err());
    assert!(stage(&head, "other").is_err());
    let marker = test.repo.root().join(".git/CHERRY_PICK_HEAD");
    fs::write(&marker, format!("{base}\n")).unwrap();
    assert!(stage(&head, "main").is_err());
    fs::remove_file(marker).unwrap();

    assert_eq!(test.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(test.git(&["status", "--porcelain"]), "");
}
