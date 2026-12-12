use std::{
    fs,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use gitui_rs::git::{Area, RefreshScope, Repository, Watch};
use gitui_rs::patch::Previews;

const POLL: Duration = Duration::from_millis(50);
const TIMEOUT: Duration = Duration::from_secs(5);

fn git(path: &Path, args: &[&str]) {
    let output = Command::new("git").current_dir(path).args(args).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

fn init(path: &Path) {
    git(path, &["init", "-b", "main"]);
    fs::write(path.join("tracked.txt"), "base\n").unwrap();
    git(path, &["add", "tracked.txt"]);
    commit(path, "initial");
}

fn commit(path: &Path, message: &str) {
    git(
        path,
        &[
            "-c",
            "user.name=Watch Test",
            "-c",
            "user.email=watch@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            message,
        ],
    );
}

fn expect_refresh(watch: &Watch, matches: impl Fn(&RefreshScope) -> bool) -> RefreshScope {
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        if let Some(scope) = watch.take_pending()
            && matches(&scope)
        {
            return scope;
        }
        thread::sleep(Duration::from_millis(15));
    }
    panic!("did not receive expected refresh");
}

fn expect_scope(watch: &Watch, expected: RefreshScope) {
    expect_refresh(watch, |scope| *scope == expected);
}

fn expect_file(watch: &Watch, name: &str) -> RefreshScope {
    expect_refresh(
        watch,
        |scope| matches!(scope, RefreshScope::Paths(paths) if paths.contains(Path::new(name))),
    )
}

#[test]
fn native_detects_atomic_save_external_stage_and_commit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    init(path);
    let repo = Repository::open(path).unwrap();
    let watch = Watch::native(&repo).unwrap().expect("native watcher");

    fs::write(path.join(".tmp"), "new\n").unwrap();
    fs::rename(path.join(".tmp"), path.join("tracked.txt")).unwrap();
    expect_file(&watch, "tracked.txt");
    assert!(repo.status().unwrap().changes.iter().any(|change| change.area == Area::Working));

    git(path, &["add", "tracked.txt"]);
    expect_scope(&watch, RefreshScope::Working);
    assert_eq!(repo.status().unwrap().commit_state(), gitui_rs::git::CommitState::Ready(1));

    commit(path, "external");
    expect_scope(&watch, RefreshScope::Repository);
    assert_eq!(repo.recent_commits().unwrap()[0].subject, "external");
}

#[test]
fn native_detects_shared_refs_for_linked_worktrees() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("main");
    fs::create_dir(&path).unwrap();
    init(&path);
    let name = if cfg!(windows) { "linked worktree" } else { "linked\nworktree" };
    let linked = dir.path().join(name);
    git(&path, &["worktree", "add", "--detach", linked.to_str().unwrap()]);
    let repo = Repository::open(&linked).unwrap();
    let watch = Watch::native(&repo).unwrap().expect("native watcher");

    fs::write(linked.join("tracked.txt"), "worktree edit\n").unwrap();
    expect_file(&watch, "tracked.txt");
    git(&linked, &["add", "tracked.txt"]);
    expect_scope(&watch, RefreshScope::Working);
    assert_eq!(repo.status().unwrap().changes[0].area, Area::Staged);

    git(&path, &["branch", "external"]);
    expect_scope(&watch, RefreshScope::Repository);
    assert!(
        repo.locations()
            .unwrap()
            .iter()
            .flat_map(|group| &group.refs)
            .any(|reference| reference.name == "external")
    );
}

#[test]
fn native_detects_external_worktree_changes_from_main_and_linked_roots() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main");
    fs::create_dir(&main).unwrap();
    init(&main);
    let observer = dir.path().join("observer");
    git(&main, &["worktree", "add", "--detach", observer.to_str().unwrap()]);
    let main = Repository::open(&main).unwrap();
    let observer = Repository::open(&observer).unwrap();
    let target = dir.path().join("external");
    let path = target.to_str().unwrap();
    for args in [
        &(["worktree", "add", "--detach", path])[..],
        &["worktree", "lock", path],
        &["worktree", "unlock", path],
        &["worktree", "remove", path],
    ] {
        let main_watch = Watch::native(&main).unwrap().expect("native watcher");
        let linked_watch = Watch::native(&observer).unwrap().expect("native watcher");
        git(main.root(), args);
        expect_scope(&main_watch, RefreshScope::Repository);
        expect_scope(&linked_watch, RefreshScope::Repository);
        let list = observer.worktrees().unwrap();
        assert_eq!(list.entries.len(), if args[1] == "remove" { 2 } else { 3 });
        assert_eq!(list.entries.iter().any(|entry| entry.locked), args[1] == "lock");
    }
}

#[test]
fn native_detects_a_sibling_rebase_without_a_head_change() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main");
    fs::create_dir(&main).unwrap();
    init(&main);
    git(&main, &["worktree", "add", "--detach", "../side"]);
    let repo = Repository::open(&main).unwrap();
    let rebase = main.join(".git/worktrees/side/rebase-merge");
    fs::create_dir(&rebase).unwrap();
    let watch = Watch::native(&repo).unwrap().expect("native watcher");
    fs::write(rebase.join("head-name"), "refs/heads/topic\n").unwrap();
    expect_scope(&watch, RefreshScope::Repository);
    assert!(!repo.worktrees().unwrap().branch_available("topic"));
}

#[test]
fn polling_detects_diff_changes_even_when_git_status_is_identical() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    init(path);
    fs::write(path.join("tracked.txt"), "edit\n").unwrap();
    let repo = Repository::open(path).unwrap();
    let before = repo.status().unwrap();
    let watch = Watch::poll(&repo, POLL).unwrap();

    fs::write(path.join("tracked.txt"), "live\n").unwrap();
    expect_file(&watch, "tracked.txt");
    let after = repo.status().unwrap();
    assert!(before.changes == after.changes);
    assert_eq!(after.previous_rows(&before), [Some(0)]);
    assert!(repo.diff(&after.changes[0]).unwrap().contains("+live"));

    git(path, &["add", "tracked.txt"]);
    expect_scope(&watch, RefreshScope::Working);
    let staged = repo.status().unwrap();
    assert_eq!(staged.changes[0].area, Area::Staged);
    assert_eq!(staged.previous_rows(&after), [None]);
}

#[test]
fn polling_a_file_only_invalidates_its_unstaged_preview() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    init(path);
    fs::write(path.join("tracked.txt"), "staged\n").unwrap();
    git(path, &["add", "tracked.txt"]);
    fs::write(path.join("tracked.txt"), "edit\n").unwrap();
    fs::write(path.join("unrelated.txt"), "unrelated\n").unwrap();
    let repo = Repository::open(path).unwrap();
    let status = repo.status().unwrap();
    let mut previews = Previews::default();
    previews.toggle_all(status.changes.len());
    for (index, change) in status.changes.iter().enumerate() {
        previews.finish(index, repo.diff(change));
    }

    let watch = Watch::poll(&repo, POLL).unwrap();
    fs::write(path.join("tracked.txt"), "live\n").unwrap();
    let scope = expect_file(&watch, "tracked.txt");
    assert!(repo.status().unwrap() == status);
    assert!(previews.invalidate(|index| scope.affects(&status.changes[index])));
    for (index, change) in status.changes.iter().enumerate() {
        assert_eq!(previews.needs_load(index), change.area == Area::Working);
    }
}

#[cfg(windows)]
#[test]
fn watcher_invalidates_a_preview_regardless_of_windows_path_case() {
    use gitui_rs::git::{Change, ChangedFile};

    let mut change = Change {
        file: ChangedFile { path: "文档/Note.md".into(), old_path: None, code: 'M', stats: None },
        area: Area::Working,
    };
    for path in [r"文档\note.MD", "文档"] {
        let scope = RefreshScope::Paths([path.into()].into());
        assert!(scope.affects(&change));
    }
    let scope = RefreshScope::Paths([r"文档\other.md".into()].into());
    assert!(!scope.affects(&change));
    change.area = Area::Staged;
    let scope = RefreshScope::Paths([r"文档\note.MD".into()].into());
    assert!(!scope.affects(&change));
}

#[test]
fn polling_ignores_git_objects_and_locks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    init(path);
    let repo = Repository::open(path).unwrap();
    let watch = Watch::poll(&repo, POLL).unwrap();

    fs::write(path.join(".git/objects/new"), "object").unwrap();
    fs::write(path.join(".git/index.lock"), "lock").unwrap();
    fs::write(path.join(".git/refs/heads/other.lock"), "lock").unwrap();
    thread::sleep(POLL * 5);
    // Creating a ref lock can change the directory mtime, but neither it nor
    // object writes represent changes to the index, working tree or refs.
    assert_eq!(watch.take_pending(), None);
}
