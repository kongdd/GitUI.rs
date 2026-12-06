use std::{fs, path::Path, process::Command};

use gitui_rs::git::{
    RefGroup, Repository,
    history::{BranchAction, BranchSearch, CommitAction, HistoryBranch, HistoryFilter, ResetMode},
};
use tempfile::{TempDir, tempdir};

struct Repo {
    _dir: TempDir,
    repo: Repository,
}

impl Repo {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        git(dir.path(), &["init", "-b", "main"]);
        let repo = Repository::open(dir.path()).unwrap();
        let test = Self { _dir: dir, repo };
        for (key, value) in [
            ("user.name", "GitUI Test"),
            ("user.email", "test@example.com"),
            ("commit.gpgsign", "false"),
        ] {
            test.git(&["config", key, value]);
        }
        test
    }

    fn git(&self, args: &[&str]) -> String {
        git(self.repo.root(), args)
    }

    fn write(&self, file: &str, value: &str) {
        fs::write(self.repo.root().join(file), value).unwrap();
    }

    fn commit(&self, file: &str, value: &str, message: &str) -> String {
        self.write(file, value);
        self.git(&["add", "--", file]);
        self.git(&["commit", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn branch(&self, name: &str) -> HistoryBranch {
        self.repo
            .locations()
            .unwrap()
            .iter()
            .flat_map(RefGroup::branches)
            .find(|branch| branch.name == name)
            .unwrap()
    }

    fn remote(&self) -> TempDir {
        let remote = tempdir().unwrap();
        git(remote.path(), &["init", "--bare"]);
        self.git(&["remote", "add", "origin", remote.path().to_str().unwrap()]);
        remote
    }
}

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git").current_dir(path).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim_end().to_owned()
}

#[test]
fn commit_menu_hides_working_row_detached_reset_and_merge_only_actions() {
    use CommitAction::*;
    let test = Repo::new();
    let base = test.commit("a", "base", "base");
    test.git(&["switch", "-c", "topic"]);
    test.commit("b", "topic", "topic");
    test.git(&["switch", "main"]);
    test.commit("c", "main", "main");
    test.git(&["merge", "--no-ff", "--no-edit", "topic"]);
    let (commits, head) = test.repo.branch_history().unwrap();
    let status = test.repo.status().unwrap();
    let merge = commits.iter().find(|commit| Some(commit.id()) == head.as_deref());
    let root = commits.iter().find(|commit| commit.id() == base);
    assert_eq!(merge.unwrap().parents.len(), 2);
    for action in [
        Checkout,
        Revert,
        CherryPick,
        Copy,
        CreateBranch,
        CreateTag,
        EditMessage,
        Reset(ResetMode::Hard),
    ] {
        assert!(!action.shows(None, head.as_deref(), &status), "{action:?}");
    }
    assert!(Checkout.shows(merge, head.as_deref(), &status));
    assert!(EditMessage.shows(merge, head.as_deref(), &status));
    assert!(!EditMessage.shows(root, head.as_deref(), &status));
    for action in [Revert, CherryPick] {
        assert!(action.shows(root, head.as_deref(), &status));
        assert!(!action.shows(merge, head.as_deref(), &status));
    }
    for mode in ResetMode::ALL {
        assert!(Reset(mode).shows(root, head.as_deref(), &status));
    }
    test.repo.act_on_commit(Checkout, &base, None, None, "").unwrap();
    let detached = test.repo.status().unwrap();
    assert_eq!(detached.local_branch(), None);
    assert!(!Reset(ResetMode::Mixed).shows(root, Some(&base), &detached));
    assert!(Copy.shows(root, Some(&base), &detached));
    assert!(!CherryPick.enabled(&base, Some(&base)));
    assert!(CherryPick.enabled(&base, head.as_deref()));
}

#[test]
fn branch_menu_distinguishes_local_current_remote_and_upstream() {
    use BranchAction::*;
    let test = Repo::new();
    let base = test.commit("a", "base", "base");
    let _remote = test.remote();
    test.git(&["push", "-u", "origin", "main"]);
    test.git(&["branch", "topic"]);
    test.git(&["tag", "v1"]);
    let local = test.branch("main");
    let topic = test.branch("topic");
    let remote = test.branch("origin/main");
    assert_eq!(local.id, base);
    assert_eq!(topic.id, base);
    assert_eq!(remote.id, base);
    let shown = |branch: &HistoryBranch| {
        BranchAction::ALL
            .into_iter()
            .filter(|&action| branch.shows(action, true))
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(&local), [Checkout, Delete, Rename, Copy, SetUpstream, UnsetUpstream, Search]);
    assert_eq!(shown(&topic), [Checkout, Delete, Rename, Copy, SetUpstream, Search]);
    assert_eq!(shown(&remote), [Delete, Copy]);
    assert!(!topic.shows(SetUpstream, false));
    assert!(!local.enabled(Delete, Some("main")));
    assert!(topic.enabled(Delete, Some("main")));
    assert!(remote.enabled(Delete, Some("main")));
    assert!(
        !test
            .repo
            .locations()
            .unwrap()
            .iter()
            .flat_map(RefGroup::branches)
            .any(|branch| branch.name == "v1")
    );
}

#[test]
fn branch_visibility_and_search_only_walk_matching_refs() {
    let test = Repo::new();
    let base = test.commit("a", "base", "base");
    test.git(&["switch", "-c", "topic"]);
    let tip = test.commit("a", "topic", "Fix [One]");
    test.git(&["switch", "main"]);
    test.commit("a", "main", "Fix [Two]");
    let branches = [test.branch("topic"), test.branch("main")];
    let mut filter = HistoryFilter::default();
    filter.hide(branches.clone());
    let (commits, head) = test.repo.filtered_history(&filter).unwrap();
    assert!(filter.has_hidden());
    assert!(commits.iter().any(|commit| Some(commit.id()) == head.as_deref()));
    assert!(commits.iter().any(|commit| commit.id() == base));
    assert!(!commits.iter().any(|commit| commit.id() == tip));
    let mut locations = test.repo.locations().unwrap();
    filter.filter_locations(&mut locations);
    assert!(locations.iter().flat_map(RefGroup::branches).next().is_none());
    filter.show_all();
    assert!(!filter.has_hidden());
    assert!(test.repo.filtered_history(&filter).unwrap().0.iter().any(|commit| commit.id() == tip));
    filter.search = Some(BranchSearch { branch: branches[0].clone(), query: "FIX [".into() });
    let (matches, _) = test.repo.filtered_history(&filter).unwrap();
    assert_eq!(matches.iter().map(|commit| commit.id()).collect::<Vec<_>>(), [&tip]);
}

#[test]
fn reset_modes_preserve_or_discard_only_the_expected_changes() {
    for mode in ResetMode::ALL {
        let test = Repo::new();
        let base = test.commit("a", "base", "base");
        let head = test.commit("a", "head", "head");
        test.write("a", "staged");
        test.git(&["add", "a"]);
        test.write("a", "working");
        let reset = test.repo.act_on_commit(
            CommitAction::Reset(mode),
            &base,
            Some(&head),
            Some("main"),
            "",
        );
        let (expected_head, index, worktree) = match mode {
            ResetMode::Soft => (&base, "staged", "working"),
            ResetMode::Mixed => (&base, "base", "working"),
            ResetMode::Keep => (&head, "staged", "working"),
            ResetMode::Hard => (&base, "base", "base"),
        };
        assert_eq!(reset.is_err(), mode == ResetMode::Keep, "{reset:?}");
        assert_eq!(test.git(&["rev-parse", "HEAD"]), *expected_head);
        assert_eq!(test.git(&["show", ":a"]), index);
        assert_eq!(fs::read_to_string(test.repo.root().join("a")).unwrap(), worktree);
    }
}

#[test]
fn captured_head_and_branch_prevent_stale_reset_or_delete() {
    let test = Repo::new();
    let base = test.commit("a", "base", "base");
    test.git(&["branch", "topic"]);
    let topic = test.branch("topic");
    let current = test.commit("a", "current", "current");
    assert!(
        test.repo
            .act_on_commit(
                CommitAction::Reset(ResetMode::Hard),
                &base,
                Some(&base),
                Some("main"),
                ""
            )
            .is_err()
    );
    test.git(&["branch", "-f", "topic", &current]);
    assert!(test.repo.act_on_branch(BranchAction::Delete, &topic, "").is_err());
    assert_eq!(test.git(&["rev-parse", "HEAD"]), current);
    assert_eq!(test.branch("topic").id, current);
}

#[test]
fn commit_actions_use_the_selected_hash_and_reword_keeps_the_index() {
    let test = Repo::new();
    let base = test.commit("a", "base", "base");
    let head = test.commit("a", "head", "head");
    let repo = &test.repo;
    repo.act_on_commit(CommitAction::CreateBranch, &base, None, None, "topic").unwrap();
    repo.act_on_commit(CommitAction::CreateTag, &base, None, None, "v1").unwrap();
    assert_eq!(test.git(&["rev-parse", "v1"]), base);
    let branch = test.branch("topic");
    repo.act_on_branch(BranchAction::Checkout, &branch, "").unwrap();
    assert_eq!(test.git(&["rev-parse", "HEAD"]), base);
    repo.act_on_commit(CommitAction::CherryPick, &head, Some(&base), Some("topic"), "").unwrap();
    let head = test.git(&["rev-parse", "HEAD"]);
    test.write("b", "staged");
    test.git(&["add", "b"]);
    repo.act_on_commit(
        CommitAction::EditMessage,
        &head,
        Some(&head),
        Some("topic"),
        "new subject\n\nbody",
    )
    .unwrap();
    let reworded = test.git(&["rev-parse", "HEAD"]);
    assert_eq!(repo.commit_message(&reworded).unwrap(), "new subject\n\nbody");
    assert_eq!(test.git(&["diff", "--cached", "--name-only"]), "b");
    assert_eq!(test.git(&["diff", "--name-only", &head, &reworded]), "");
    test.git(&["reset", "--mixed", "HEAD"]);
    repo.act_on_commit(CommitAction::Revert, &reworded, Some(&reworded), Some("topic"), "")
        .unwrap();
    assert_eq!(test.git(&["show", "HEAD:a"]), "base");
}

#[test]
fn branch_actions_rename_set_unset_and_delete_safely() {
    let test = Repo::new();
    test.commit("a", "base", "base");
    let _remote = test.remote();
    test.git(&["push", "origin", "main"]);
    test.git(&["branch", "topic"]);
    let repo = &test.repo;
    repo.act_on_branch(BranchAction::Rename, &test.branch("topic"), "renamed").unwrap();
    let branch = test.branch("renamed");
    repo.act_on_branch(BranchAction::SetUpstream, &branch, "origin/main").unwrap();
    assert_eq!(test.git(&["rev-parse", "--abbrev-ref", "renamed@{u}"]), "origin/main");
    repo.act_on_branch(BranchAction::UnsetUpstream, &branch, "").unwrap();
    assert!(!test.branch("renamed").shows(BranchAction::UnsetUpstream, true));
    repo.act_on_branch(BranchAction::Delete, &branch, "").unwrap();
    assert_eq!(test.git(&["branch", "--list", "renamed"]), "");
}

#[test]
fn remote_delete_respects_a_lease_and_deletes_only_the_selected_branch() {
    let test = Repo::new();
    test.commit("a", "base", "base");
    let remote = test.remote();
    test.git(&["push", "origin", "main", "main:topic"]);
    let stale = test.branch("origin/topic");
    let head = test.commit("a", "new", "new");
    test.git(&["push", "origin", "main"]);
    git(remote.path(), &["update-ref", "refs/heads/topic", &head]);
    let repo = &test.repo;
    assert!(repo.act_on_branch(BranchAction::Delete, &stale, "").is_err());
    assert_eq!(git(remote.path(), &["rev-parse", "refs/heads/topic"]), head);
    test.git(&["fetch", "origin"]);
    repo.act_on_branch(BranchAction::Delete, &test.branch("origin/topic"), "").unwrap();
    assert_eq!(
        git(remote.path(), &["for-each-ref", "--format=%(refname)", "refs/heads"]),
        "refs/heads/main"
    );
}
