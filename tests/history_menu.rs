use std::{fs, path::Path, process::Command};

use gitui_rs::git::{
    RefGroup, Repository,
    history::{
        BranchAction, BranchDelete, BranchSearch, CommitAction, EditPlan, HistoryBranch,
        HistoryEdit, HistoryFilter, HistoryOperation, RefScope, ResetMode, history_edits,
    },
};
use gitui_rs::history_graph::HistoryGraph;
use tempfile::{TempDir, tempdir};

#[path = "git/stage_commit_file.rs"]
mod stage_commit_file;

struct Repo {
    _dir: TempDir,
    repo: Repository,
}

impl Repo {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        git(dir.path(), &["init", "-b", "main"]);
        git(dir.path(), &["config", "core.autocrlf", "false"]);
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

    fn linear() -> Self {
        let test = Self::new();
        for name in ["a", "b", "c", "d"] {
            test.commit(name, name, name);
        }
        test
    }

    fn edits(&self, indices: &[usize]) -> Vec<EditPlan> {
        let (commits, head) = self.repo.branch_history().unwrap();
        history_edits(
            &commits,
            head.as_deref(),
            &self.repo.history_ancestors(&commits, head.as_deref(), None).unwrap(),
            &self.repo.status().unwrap(),
            self.repo.history_operation().unwrap(),
            indices,
        )
    }

    fn edit(&self, action: HistoryEdit, indices: &[usize], message: &str) -> anyhow::Result<()> {
        let plan = self.edits(indices).into_iter().find(|plan| plan.action() == action).unwrap();
        self.repo.edit_history(&plan, message)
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
fn edit_menu_matches_the_selection_and_worktree() {
    use HistoryEdit::*;
    let test = Repo::linear();
    let actions = |indices: &[usize]| -> Vec<_> {
        test.edits(indices).iter().map(EditPlan::action).collect()
    };
    assert!(actions(&[]).is_empty());
    assert_eq!(actions(&[0]), [Message, Contents, SquashParent, MoveDown, Drop]);
    assert_eq!(actions(&[1]), [Message, Contents, SquashParent, MoveUp, MoveDown, Drop]);
    assert_eq!(actions(&[3]), [Message, Contents, MoveUp, Drop]);
    assert_eq!(actions(&[2, 1]), [Squash, Fixup, Drop]);
    assert_eq!(actions(&[0, 2]), [Drop]);
    assert_eq!(actions(&[0, 1, 2, 3]), [Squash, Fixup]);

    test.git(&["switch", "--detach"]);
    assert_eq!(actions(&[0]), [Message]);
    assert!(actions(&[1]).is_empty());
}

#[test]
fn dirty_worktree_keeps_edit_commands_visible_but_blocks_rebase() {
    use HistoryEdit::*;
    let test = Repo::linear();
    let enabled = |indices: &[usize]| -> Vec<_> {
        let dirty = test.repo.status().unwrap().has_changes();
        test.edits(indices)
            .iter()
            .filter(|plan| plan.worktree_blocker(dirty).is_none())
            .map(EditPlan::action)
            .collect()
    };
    assert!(enabled(&[1]).contains(&Message));

    test.write("untracked", "dirty");
    assert_eq!(enabled(&[0]), [Message]);
    assert_eq!(enabled(&[1]), [Message]);
    assert!(enabled(&[0, 1]).is_empty());
    assert!(test.edits(&[1]).iter().any(|plan| plan.action() == Message));
    assert!(test.edits(&[0, 1]).iter().any(|plan| plan.action() == Squash));

    fs::remove_file(test.repo.root().join("untracked")).unwrap();
    assert!(enabled(&[1]).contains(&Contents));
}

#[test]
fn edit_menu_rewords_through_merges_but_hides_unmerged_branches() {
    let test = Repo::new();
    test.commit("root", "root", "root");
    test.git(&["switch", "-c", "topic"]);
    let side = test.commit("side", "side", "side");
    test.git(&["switch", "main"]);
    let main = test.commit("main", "main", "main");
    let index = |id| {
        let (commits, _) = test.repo.branch_history().unwrap();
        commits.iter().position(|commit| commit.id() == id).unwrap()
    };
    let actions = |id| test.edits(&[index(id)]).iter().map(EditPlan::action).collect::<Vec<_>>();
    assert!(actions(side.as_str()).is_empty());
    test.git(&["merge", "--no-ff", "--no-edit", "topic"]);
    let merge = test.git(&["rev-parse", "HEAD"]);
    let merge_tree = test.git(&["rev-parse", "HEAD^{tree}"]);
    test.commit("tip", "tip", "tip");

    assert_eq!(actions(merge.as_str()), [HistoryEdit::Message]);
    assert_eq!(actions(main.as_str()), [HistoryEdit::Message]);
    assert_eq!(actions(side.as_str()), [HistoryEdit::Message]);
    assert!(!test.edits(&[0]).iter().any(|plan| plan.action() == HistoryEdit::MoveDown));

    test.write("tip", "dirty");
    test.edit(HistoryEdit::Message, &[index(side.as_str())], "Updated side").unwrap();
    assert_eq!(test.git(&["rev-parse", "HEAD~1^1"]), main);
    let side_reworded = test.git(&["rev-parse", "HEAD~1^2"]);
    assert_eq!(test.repo.commit_message(&side_reworded).unwrap(), "Updated side");
    assert_eq!(test.git(&["rev-parse", "topic"]), side);

    test.edit(HistoryEdit::Message, &[1], "Updated merge").unwrap();
    assert_eq!(test.git(&["show", "-s", "--format=%s", "HEAD~1"]), "Updated merge");
    assert_eq!(test.git(&["rev-parse", "HEAD~1^{tree}"]), merge_tree);
    assert_eq!(
        test.git(&["show", "-s", "--format=%P", "HEAD~1"]),
        format!("{main} {side_reworded}")
    );
    assert_eq!(fs::read_to_string(test.repo.root().join("tip")).unwrap(), "dirty");
}

#[test]
fn history_search_offers_reword_even_when_intervening_commits_are_hidden() {
    let test = Repo::linear();
    let mut filter = HistoryFilter::default();
    filter.search = Some(BranchSearch { branch: test.branch("main"), query: "a".into() });
    let (commits, head) = test.repo.filtered_history(&filter).unwrap();
    assert_eq!(commits.len(), 1);
    let ancestors =
        test.repo.history_ancestors(&commits, head.as_deref(), filter.search.as_ref()).unwrap();
    let plans = history_edits(
        &commits,
        head.as_deref(),
        &ancestors,
        &test.repo.status().unwrap(),
        None,
        &[0],
    );
    assert_eq!(plans.iter().map(EditPlan::action).collect::<Vec<_>>(), [HistoryEdit::Message]);
    test.repo.edit_history(&plans[0], "amended root").unwrap();
    let (commits, _) = test.repo.filtered_history(&filter).unwrap();
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].subject, "amended root");
}

#[test]
fn rewords_older_commit_without_touching_local_changes_or_other_refs() {
    let test = Repo::linear();
    test.git(&["branch", "other", "HEAD~1"]);
    let other = test.git(&["rev-parse", "other"]);
    let trees_and_authors = || test.git(&["log", "--format=%T %an %ae %aI"]);
    let before = trees_and_authors();
    let last_message = test.git(&["log", "-1", "--format=%B"]);
    test.write("c", "staged");
    test.git(&["add", "c"]);
    test.write("c", "unstaged");
    test.write("untracked", "untouched");

    let plan =
        test.edits(&[1]).into_iter().find(|plan| plan.action() == HistoryEdit::Message).unwrap();
    let index = test.repo.root().join(".git/index");
    let index_bytes = fs::read(&index).unwrap();
    let message = "New subject\n\nQuotes: '$HOME' and $(echo test).\n你好";
    test.repo.edit_history(&plan, message).unwrap();

    assert_eq!(fs::read(index).unwrap(), index_bytes);
    assert_eq!(fs::read_to_string(test.repo.root().join("c")).unwrap(), "unstaged");
    assert_eq!(fs::read_to_string(test.repo.root().join("untracked")).unwrap(), "untouched");
    let edited = test.git(&["rev-parse", "HEAD~1"]);
    assert_eq!(test.repo.commit_message(&edited).unwrap(), message);
    assert_eq!(test.git(&["log", "-1", "--format=%B"]), last_message);
    assert_eq!(trees_and_authors(), before);
    assert_eq!(test.git(&["rev-parse", "other"]), other);
    assert_eq!(test.repo.history_operation().unwrap(), None);
}

#[test]
fn reword_leaves_the_branch_in_place_if_signing_fails() {
    let test = Repo::linear();
    let head = test.git(&["rev-parse", "HEAD"]);
    test.git(&["config", "commit.gpgsign", "true"]);
    test.git(&["config", "gpg.format", "openpgp"]);
    test.git(&["config", "gpg.program", "/nonexistent/gitui-signer"]);
    assert!(test.edit(HistoryEdit::Message, &[1], "New message").is_err());
    assert_eq!(test.git(&["rev-parse", "HEAD"]), head);
}

#[test]
fn edits_commit_contents_and_can_abort_without_moving_the_branch() {
    let test = Repo::linear();
    let before = test.git(&["rev-parse", "HEAD"]);
    test.edit(HistoryEdit::Contents, &[2], "").unwrap();
    assert_eq!(test.repo.history_operation().unwrap(), Some(HistoryOperation::Rebase));
    assert_eq!(test.git(&["log", "-1", "--format=%s"]), "b");
    assert!(test.edits(&[0]).is_empty());
    test.write("b", "changed on rebase");
    test.git(&["add", "b"]);
    test.repo.finish_history_rebase(false).unwrap();
    assert_eq!(test.git(&["log", "--format=%s"]), "d\nc\nb\na");
    assert_eq!(test.git(&["show", "HEAD~2:b"]), "changed on rebase");
    assert_ne!(test.git(&["rev-parse", "HEAD"]), before);

    let before = test.git(&["rev-parse", "HEAD"]);
    test.edit(HistoryEdit::Contents, &[3], "").unwrap();
    test.write("a", "change to discard");
    test.git(&["add", "a"]);
    test.repo.finish_history_rebase(true).unwrap();
    assert_eq!(test.git(&["rev-parse", "HEAD"]), before);
    assert_eq!(fs::read_to_string(test.repo.root().join("a")).unwrap(), "a");
    assert_eq!(test.repo.history_operation().unwrap(), None);
}

#[test]
fn squash_and_fixup_keep_trees_and_only_fixup_discards_messages() {
    use HistoryEdit::*;
    for (action, indices, count, messages) in [
        (SquashParent, &[1][..], "3", &["b", "c"][..]),
        (Squash, &[0, 1, 2][..], "2", &["b", "c", "d"][..]),
        (Fixup, &[0, 1, 2][..], "2", &["b"][..]),
    ] {
        let test = Repo::linear();
        let tree = test.git(&["rev-parse", "HEAD^{tree}"]);
        test.edit(action, indices, "").unwrap();
        let commit = if action == SquashParent { "HEAD~1" } else { "HEAD" };
        let message = test.repo.commit_message(&test.git(&["rev-parse", commit])).unwrap();
        assert_eq!(message.lines().filter(|line| !line.is_empty()).collect::<Vec<_>>(), messages);
        assert_eq!(test.git(&["rev-list", "--count", "HEAD"]), count);
        assert_eq!(test.git(&["rev-parse", "HEAD^{tree}"]), tree);
    }
}

#[test]
fn moves_in_both_directions_and_drops_nonadjacent_commits() {
    let test = Repo::linear();
    let tree = test.git(&["rev-parse", "HEAD^{tree}"]);
    test.edit(HistoryEdit::MoveUp, &[1], "").unwrap();
    assert_eq!(test.git(&["log", "--format=%s"]), "c\nd\nb\na");
    test.edit(HistoryEdit::MoveDown, &[0], "").unwrap();
    assert_eq!(test.git(&["log", "--format=%s"]), "d\nc\nb\na");
    assert_eq!(test.git(&["rev-parse", "HEAD^{tree}"]), tree);
    test.edit(HistoryEdit::Drop, &[0, 2], "").unwrap();
    assert_eq!(test.git(&["log", "--format=%s"]), "c\na");
    assert_eq!(test.git(&["ls-files"]), "a\nc");
    test.edit(HistoryEdit::Drop, &[0], "").unwrap();
    assert_eq!(test.git(&["log", "--format=%s"]), "a");
}

#[test]
fn conflicting_drop_pauses_for_resolution() {
    let test = Repo::new();
    test.commit("file", "base\n", "a");
    test.commit("file", "second\n", "b");
    test.commit("file", "third\n", "c");
    assert!(test.edit(HistoryEdit::Drop, &[1], "").is_err());
    assert_eq!(test.repo.history_operation().unwrap(), Some(HistoryOperation::Rebase));
    assert!(!test.git(&["ls-files", "--unmerged"]).is_empty());
    assert!(test.repo.finish_history_rebase(false).is_err());

    test.write("file", "resolution\n");
    test.git(&["add", "file"]);
    test.repo.finish_history_rebase(false).unwrap();
    assert_eq!(test.git(&["log", "--format=%s"]), "c\na");
    assert_eq!(test.git(&["show", "HEAD:file"]), "resolution");
    assert_eq!(test.repo.history_operation().unwrap(), None);
}

#[test]
fn stale_or_dirty_edit_does_not_touch_history() {
    let test = Repo::linear();
    let plan =
        test.edits(&[1]).into_iter().find(|plan| plan.action() == HistoryEdit::Drop).unwrap();
    let head = test.git(&["rev-parse", "HEAD"]);
    test.write("a", "dirty");
    assert!(test.repo.edit_history(&plan, "").unwrap_err().to_string().contains("stash"));
    assert_eq!(test.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(fs::read_to_string(test.repo.root().join("a")).unwrap(), "dirty");
    test.git(&["switch", "-c", "other"]);
    assert!(test.repo.edit_history(&plan, "").unwrap_err().to_string().contains("changed"));
    assert_eq!(test.repo.history_operation().unwrap(), None);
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
        BranchAction::MENU
            .into_iter()
            .filter(|&action| branch.shows(action, true))
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(&local), [Checkout, Delete, Rename, Copy, SetUpstream, UnsetUpstream, Search]);
    assert_eq!(shown(&topic), [Checkout, Delete, Rename, Copy, SetUpstream, Search]);
    assert_eq!(shown(&remote), [CreateLocal, Checkout, Delete, Copy]);
    assert!(topic.shows(ForceDelete, false));
    assert!(!remote.shows(ForceDelete, true));
    assert!(!topic.shows(SetUpstream, false));
    assert!(!local.enabled(Delete, Some("main")));
    assert!(!local.enabled(ForceDelete, Some("main")));
    assert!(topic.enabled(Delete, Some("main")));
    assert!(topic.enabled(ForceDelete, Some("main")));
    assert!(remote.enabled(Delete, Some("main")));
    assert!(!remote.enabled(ForceDelete, Some("main")));
    for action in [Delete, ForceDelete] {
        assert!(!topic.enabled_in(action, Some("main"), true));
    }
    assert!(remote.enabled_in(Delete, Some("main"), true));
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
fn location_visibility_toggles_one_branch_or_its_group() {
    let test = Repo::new();
    let base = test.commit("a", "base", "base");
    test.git(&["switch", "-c", "topic"]);
    let tip = test.commit("a", "topic", "topic");
    test.git(&["switch", "main"]);
    test.git(&["update-ref", "refs/remotes/origin/main", &base]);
    test.git(&["tag", "v1"]);
    let locations = test.repo.locations().unwrap();
    let [local, remote, tags] = locations.as_slice() else { panic!("expected three groups") };
    let mut filter = HistoryFilter::default();
    let has_tip = |filter: &HistoryFilter| {
        test.repo.filtered_history(filter).unwrap().0.iter().any(|commit| commit.id() == tip)
    };

    assert!(local.supports_visibility() && remote.supports_visibility());
    assert!(!tags.supports_visibility());
    let topic = RefScope::Branch("topic".into());
    filter.toggle_visibility(local, &topic);
    assert!(!has_tip(&filter));
    assert!(!filter.is_hidden(local, &local.refs[0]));
    assert!(filter.is_hidden(local, &local.refs[1]));
    filter.toggle_visibility(local, &topic);
    assert!(has_tip(&filter));

    filter.toggle_visibility(local, &topic);
    filter.toggle_visibility(local, &RefScope::Group);
    assert!(local.refs.iter().all(|reference| filter.is_hidden(local, reference)));
    assert!(!filter.is_hidden(remote, &remote.refs[0]));
    filter.toggle_visibility(local, &RefScope::Group);
    filter.toggle_visibility(tags, &RefScope::Group);
    assert!(!filter.has_hidden());
    assert!(has_tip(&filter));
}

#[test]
fn hiding_a_merged_remote_branch_removes_only_its_side_of_the_graph() {
    let test = Repo::new();
    let base = test.commit("base", "base", "base");
    test.git(&["switch", "-c", "topic"]);
    let topic_commit = test.commit("topic", "one", "topic one");
    let tip = test.commit("topic", "two", "topic two");
    test.git(&["update-ref", "refs/remotes/origin/topic", &tip]);
    test.git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/topic"]);
    test.git(&["switch", "main"]);
    let main = test.commit("main", "main", "main");
    test.git(&["merge", "--no-ff", "--no-edit", "topic"]);
    let merge = test.git(&["rev-parse", "HEAD"]);
    test.git(&["update-ref", "refs/remotes/origin/merged", &merge]);
    test.git(&["branch", "-d", "topic"]);
    test.git(&["switch", "-c", "other", &main]);
    let other = test.commit("other", "other", "other");
    test.git(&["switch", "main"]);
    test.git(&["merge", "--no-ff", "--no-edit", "other"]);
    test.git(&["branch", "-d", "other"]);

    let locations = test.repo.locations().unwrap();
    let remote = locations.iter().find(|group| group.title == "Remotes").unwrap();
    let scope = RefScope::Branch("origin/topic".into());
    let mut filter = HistoryFilter::default();
    filter.toggle_visibility(remote, &scope);
    let (full, head) = test.repo.branch_history().unwrap();
    let commits = test.repo.visible_history(&filter, head.as_deref(), &locations, &[]).unwrap();
    let partial =
        test.repo.visible_history(&filter, head.as_deref(), &locations, &full[..1]).unwrap();
    assert!(partial == commits);
    let ids: Vec<_> = commits.iter().map(|commit| commit.id()).collect();
    assert!([&base, &main, &other].into_iter().all(|id| ids.contains(&id.as_str())));
    assert!([&topic_commit, &tip].into_iter().all(|id| !ids.contains(&id.as_str())));
    let index = ids.iter().position(|id| *id == merge).unwrap();
    assert_eq!(commits[index].parents, [main, tip.clone()]);
    let graph = HistoryGraph::visible(&commits, head.as_deref());
    assert_eq!(graph.rows[index + 1].outgoing.len(), 1);
    assert_eq!(graph.rows[1].outgoing.len(), 2);

    filter.toggle_visibility(remote, &scope);
    filter.toggle_visibility(remote, &RefScope::Branch("origin/merged".into()));
    let (commits, _) = test.repo.filtered_history(&filter).unwrap();
    assert!(commits.iter().any(|commit| commit.id() == tip));
    filter.toggle_visibility(remote, &RefScope::Group);
    let (commits, _) = test.repo.filtered_history(&filter).unwrap();
    assert!(!commits.iter().any(|commit| commit.id() == tip));

    // A complete snapshot can hide and restore the branch without opening Git objects.
    let root = test.repo.root();
    fs::rename(root.join(".git"), root.join("git-backup")).unwrap();
    let projected = test.repo.visible_history(&filter, head.as_deref(), &locations, &full).unwrap();
    assert_eq!(projected.len(), commits.len());
    assert!(projected.iter().all(|commit| ids.contains(&commit.id())));
    filter.show_all();
    let restored = test.repo.visible_history(&filter, head.as_deref(), &locations, &full).unwrap();
    assert!(restored == full);
}

#[test]
fn remote_folders_keep_nested_branch_names_and_toggle_only_their_refs() {
    let test = Repo::new();
    let base = test.commit("a", "base", "base");
    for name in ["origin/main", "origin/topic/a", "origin-mirror/main"] {
        test.git(&["update-ref", &format!("refs/remotes/{name}"), &base]);
    }
    test.git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
    let locations = test.repo.locations().unwrap();
    let [local, remote, tags] = locations.as_slice() else { panic!("expected three groups") };
    assert!(local.remote_branches().is_none() && tags.remote_branches().is_none());
    let folders = remote.remote_branches().unwrap();
    assert_eq!(folders.keys().copied().collect::<Vec<_>>(), ["origin", "origin-mirror"]);
    let origin = &folders["origin"];
    assert_eq!(origin.iter().map(|(label, _)| *label).collect::<Vec<_>>(), ["main", "topic/a"]);

    let mut filter = HistoryFilter::default();
    let scope = RefScope::Remote("origin".into());
    filter.toggle_visibility(remote, &RefScope::Branch("origin/main".into()));
    filter.toggle_visibility(remote, &scope);
    assert!(origin.iter().all(|(_, reference)| filter.is_hidden(remote, reference)));
    assert!(!filter.is_hidden(remote, folders["origin-mirror"][0].1));
    filter.toggle_visibility(remote, &scope);
    assert!(!filter.has_hidden());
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
fn lightweight_and_annotated_tags_take_priority_over_branch_badges() {
    let test = Repo::new();
    let base = test.commit("a", "base", "base");
    test.commit("a", "head", "head");
    test.git(&["branch", "topic", &base]);
    test.git(&["update-ref", "refs/remotes/origin/topic", &base]);
    test.git(&["-c", "tag.gpgSign=false", "tag", "v1", &base]);
    test.git(&["-c", "tag.gpgSign=false", "tag", "-a", "v2", "-m", "Release", &base]);
    test.git(&["-c", "tag.gpgSign=false", "tag", "v10", &base]);

    let groups = test.repo.locations().unwrap();
    assert_eq!(groups.iter().map(RefGroup::is_tags).collect::<Vec<_>>(), [false, false, true]);
    assert!(test.repo.sync_targets().unwrap().remotes().is_empty());
    let commit = test.repo.commit_summary(&base).unwrap();
    let names: Vec<_> = RefGroup::commit_refs(&groups, &commit)
        .map(|(_, reference)| reference.name.as_str())
        .collect();
    assert_eq!(names, ["v10", "v2", "v1", "topic", "origin/topic"]);
    let head = test.repo.commit_summary("HEAD").unwrap();
    assert!(RefGroup::commit_refs(&groups, &head).all(|(group, _)| !group.is_tags()));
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
fn remote_checkout_creates_a_tracking_branch_without_replacing_a_local_branch() {
    let test = Repo::new();
    let base = test.commit("a", "base", "base");
    let _remote = test.remote();
    test.git(&["push", "origin", "HEAD:refs/heads/feature/topic"]);
    let branch = test.branch("origin/feature/topic");
    let (_, name) = branch.remote_parts(["origin"].into_iter()).unwrap();
    assert_eq!(name, "feature/topic");

    let main = test.commit("a", "local", "local");
    let checkout = |name| test.repo.act_on_branch(BranchAction::CreateLocal, &branch, name);
    assert!(checkout("main").is_err());
    assert_eq!(test.git(&["rev-parse", "main"]), main);

    checkout(name).unwrap();
    assert_eq!(test.git(&["branch", "--show-current"]), name);
    assert_eq!(test.git(&["rev-parse", "HEAD"]), base);
    assert_eq!(test.git(&["rev-parse", "--abbrev-ref", "@{u}"]), branch.name);
}

#[test]
fn remote_delete_respects_a_lease_and_deletes_only_the_selected_branch() {
    let test = Repo::new();
    let base = test.commit("a", "base", "base");
    test.git(&["branch", "topic", &base]);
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
    let remote_topic = test.branch("origin/topic");
    assert!(repo.act_on_branch(BranchAction::ForceDelete, &remote_topic, "").is_err());
    repo.act_on_branch(BranchAction::Delete, &remote_topic, "").unwrap();
    assert_eq!(
        git(remote.path(), &["for-each-ref", "--format=%(refname)", "refs/heads"]),
        "refs/heads/main"
    );
    assert_eq!(test.git(&["rev-parse", "refs/heads/topic"]), base);
}

#[test]
fn normal_delete_checks_the_upstream_even_when_the_branch_is_merged_into_head() {
    let test = Repo::new();
    test.commit("a", "base", "base");
    test.git(&["branch", "upstream"]);
    let tip = test.commit("a", "next", "next");
    test.git(&["branch", "feature/topic"]);
    test.git(&["branch", "--set-upstream-to=upstream", "feature/topic"]);
    let branch = test.branch("feature/topic");
    assert_eq!(test.repo.delete_branch(&branch, false).unwrap(), BranchDelete::NotFullyMerged);
    assert_eq!(test.git(&["rev-parse", "feature/topic"]), tip);
}

#[test]
fn force_delete_removes_an_unmerged_local_branch_without_touching_the_remote() {
    let test = Repo::new();
    let base = test.commit("a", "base", "base");
    let remote = test.remote();
    test.git(&["push", "origin", "main"]);
    test.git(&["switch", "-c", "topic"]);
    let tip = test.commit("b", "topic", "topic");
    test.git(&["push", "origin", "topic"]);
    test.git(&["switch", "main"]);
    let topic = test.branch("topic");
    let repo = &test.repo;
    assert_eq!(repo.delete_branch(&topic, false).unwrap(), BranchDelete::NotFullyMerged);
    assert!(repo.act_on_branch(BranchAction::Delete, &topic, "").is_err());
    assert_eq!(test.git(&["rev-parse", "refs/heads/topic"]), tip);
    assert_eq!(git(remote.path(), &["rev-parse", "refs/heads/topic"]), tip);
    test.git(&["branch", "--set-upstream-to=origin/topic", "topic"]);
    assert_eq!(repo.delete_branch(&topic, true).unwrap(), BranchDelete::Deleted);
    assert_eq!(test.git(&["branch", "--list", "topic"]), "");
    assert!(!test.git(&["config", "--local", "--list"]).contains("branch.topic."));
    assert_eq!(test.git(&["rev-parse", "refs/remotes/origin/topic"]), tip);
    assert_eq!(git(remote.path(), &["rev-parse", "refs/heads/topic"]), tip);
    let other = test.git(&["rev-parse", "refs/heads/main"]);
    assert_eq!(other, base);
}

#[test]
fn branch_deletion_protects_the_current_branch_and_other_worktrees() {
    let test = Repo::new();
    let base = test.commit("a", "base", "base");
    test.git(&["branch", "topic"]);
    let linked = test._dir.path().join("linked");
    test.git(&["worktree", "add", linked.to_str().unwrap(), "topic"]);
    let repo = &test.repo;
    let main = test.branch("main");
    let topic = test.branch("topic");
    assert!(repo.worktree_branches().unwrap().iter().any(|name| name == "topic"));
    for action in [BranchAction::Delete, BranchAction::ForceDelete] {
        assert!(repo.act_on_branch(action, &main, "").is_err());
        assert!(repo.act_on_branch(action, &topic, "").is_err());
    }
    assert_eq!(test.git(&["rev-parse", "refs/heads/main"]), base);
    assert_eq!(test.git(&["rev-parse", "refs/heads/topic"]), base);
    test.git(&["worktree", "remove", linked.to_str().unwrap()]);
    let bisect = repo.root().join(".git/BISECT_START");
    fs::write(&bisect, "topic\n").unwrap();
    assert!(repo.delete_branch(&topic, true).is_err());
    fs::remove_file(bisect).unwrap();
    repo.act_on_branch(BranchAction::Delete, &topic, "").unwrap();
    assert_eq!(test.git(&["branch", "--list", "topic"]), "");
}
