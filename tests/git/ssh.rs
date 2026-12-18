#[cfg(unix)]
use std::{os::unix::fs::PermissionsExt, process::Command};

#[cfg(unix)]
use crate::git::{Area, SyncAction};

use super::*;

#[cfg(unix)]
#[path = "ssh/loopback.rs"]
mod loopback;

#[cfg(unix)]
#[path = "ssh/write.rs"]
mod write;

#[test]
fn parses_directory_addresses_and_clone_sources_separately() {
    let root: SshLocation = "ssh://lab:/".parse().unwrap();
    assert_eq!(root.path, Path::new("/"));
    for address in ["ssh://lab", "ssh://lab:~"] {
        let home: SshLocation = address.parse().unwrap();
        assert_eq!(home.path, Path::new("~"));
    }
    let location: SshLocation = "ssh://dev@[::1]:2222/srv/app with spaces".parse().unwrap();
    assert_eq!(location.host.to_string(), "dev@[::1]:2222");
    assert_eq!(location.path, Path::new("/srv/app with spaces"));
    let home: SshLocation = "ssh://lab:~/projects".parse().unwrap();
    assert_eq!(home.path, Path::new("~/projects"));
    let encoded: SshLocation = "ssh://lab/~/app%20with%25.git".parse().unwrap();
    assert_eq!(encoded.path, Path::new("~/app with%.git"));
    let literal: SshLocation = "ssh://lab:~/app%20with%25.git".parse().unwrap();
    assert_eq!(literal.path, Path::new("~/app%20with%25.git"));
    let clone: SshClone = "ssh://lab/srv/app%20with%25.git".parse().unwrap();
    assert_eq!(clone.name, "app with%");
    let scp: SshClone = "git@lab:srv/app%20with%25.git".parse().unwrap();
    assert_eq!(scp.name, "app%20with%25");

    for invalid in [
        "ssh://-oProxyCommand=x:/",
        "ssh://lab:0/",
        "ssh://lab:abc/",
        "ssh://[::1]oops/",
        "ssh://lab/invalid%00name",
        "git@lab:team/app.git",
    ] {
        assert!(invalid.parse::<SshLocation>().is_err(), "{invalid}");
    }
    for source in
        ["git@lab:team/app.git", "ssh://git@lab:2222/team/app.git", "git@[::1]:team/app.git"]
    {
        assert_eq!(source.parse::<SshClone>().unwrap().name, "app");
    }
    for invalid in [
        "ssh://lab:/app",
        "ssh://lab:~",
        "ssh://lab:/",
        "ssh://lab/invalid%00name",
        "lab:..",
        "lab::command",
        "https://lab/app.git",
    ] {
        assert!(invalid.parse::<SshClone>().is_err(), "{invalid}");
    }
}

#[test]
fn cli_shorthand_preserves_literal_remote_paths() {
    for (input, path) in [
        ("mac:projects/app%20repo", "~/projects/app%20repo"),
        ("mac:/srv/app repo", "/srv/app repo"),
        ("mac:~/app", "~/app"),
        ("mac:", "~"),
    ] {
        let url = cli_address(OsStr::new(input)).unwrap();
        let location: SshLocation = url.parse().unwrap();
        assert_eq!(location.hostname(), "mac");
        assert_eq!(location.path(), Path::new(path));
    }
}

#[test]
fn repository_tabs_distinguish_ssh_hosts_from_local_repositories() {
    use crate::ui::repo_tab_name;

    assert_eq!(repo_tab_name(Path::new("/projects/hello"), None), "hello");
    for (address, name) in [
        ("ssh://dev@amd:2222/projects/hello", "amd:hello"),
        ("ssh://lab/projects/hello", "lab:hello"),
        ("ssh://[::1]/projects/hello", "[::1]:hello"),
    ] {
        let location: SshLocation = address.parse().unwrap();
        assert_eq!(repo_tab_name(location.path(), Some(location.hostname())), name);
    }
}

#[test]
fn ssh_address_matches_only_the_open_worktree() {
    let location: SshLocation = "ssh://dev@amd:2222/projects/hello%20world".parse().unwrap();
    let mut repo = Repository { root: location.path.clone(), ssh: None };
    assert!(!location.matches_repository(&repo));
    repo.ssh = Some(Connection::new(location.host.clone()).unwrap());
    for (address, matches) in [
        ("ssh://dev@amd:2222/projects/hello world", true),
        ("ssh://dev@amd:2222/projects/hello%20world/", true),
        ("ssh://other@amd:2222/projects/hello%20world", false),
        ("ssh://dev@amd:22/projects/hello%20world", false),
        ("ssh://dev@other:2222/projects/hello%20world", false),
        ("ssh://dev@amd:2222/projects/other", false),
    ] {
        let location: SshLocation = address.parse().unwrap();
        assert_eq!(location.matches_repository(&repo), matches, "{address}");
    }
}

#[test]
fn ssh_editor_commands_open_remote_urls_not_local_paths() {
    use crate::repository_app::RepositoryApps;

    let location: SshLocation = "ssh://dev@[::1]:2222/srv/hello%20%23%25".parse().unwrap();
    let repo =
        Repository { root: location.path, ssh: Some(Connection::new(location.host).unwrap()) };
    let apps = RepositoryApps::default();
    let [code, zed, terminal] = apps.all() else { panic!("expected built-in apps") };

    let details = serde_json::json!({ "hostName": "::1", "user": "dev", "port": 2222 });
    let authority: String = details.to_string().bytes().map(|byte| format!("{byte:02x}")).collect();
    let vscode_url = format!("vscode://vscode-remote/ssh-remote+{authority}/srv/hello%20%23%25/");
    for (app, url) in
        [(code, vscode_url.as_str()), (zed, "zed://ssh/dev@[::1]:2222/srv/hello%20%23%25")]
    {
        let command = app.repository_command(&repo).unwrap();
        assert_eq!(command.get_program(), "/usr/bin/open");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["-b", app.bundle_id.as_str(), "-u", url].map(OsStr::new)
        );
    }
    assert!(terminal.repository_command(&repo).is_err());
}

#[test]
fn ssh_review_offers_only_worktree_files_without_checking_a_local_path() {
    use crate::{
        git::{Area, Change, ChangedFile},
        repository_app::ReviewTarget,
    };

    let location: SshLocation = "ssh://lab/repo".parse().unwrap();
    let repo =
        Repository { root: location.path, ssh: Some(Connection::new(location.host).unwrap()) };
    for (area, code, expected) in [
        (Area::Working, 'M', true),
        (Area::Untracked, '?', true),
        (Area::Working, 'D', false),
        (Area::Staged, 'M', false),
        (Area::Conflicted, 'U', false),
    ] {
        let file =
            ChangedFile { path: "remote-only.txt".into(), old_path: None, code, stats: None };
        let target = ReviewTarget::for_change(&repo, &Change { area, file });
        assert_eq!(target.is_some(), expected);
        if let Some(target) = target {
            assert_eq!(target.is_available(), cfg!(any(target_os = "macos", windows)));
        }
    }
}

#[cfg(unix)]
fn git(path: &Path, args: &[&str]) {
    let output = Command::new("git").current_dir(path).args(args).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[cfg(unix)]
fn mock_ssh(home: &Path, setup: &str) -> Connection {
    let client = home.join("ssh");
    fs::write(
        &client,
        format!(
            "#!/bin/sh\nfor command do :; done\n{setup}\nHOME=${{0%/*}} exec sh -c \"$command\"\n"
        ),
    )
    .unwrap();
    fs::set_permissions(&client, fs::Permissions::from_mode(0o700)).unwrap();
    let mut ssh = Connection::new(Host::split("lab").unwrap().0).unwrap();
    ssh.client = client;
    ssh
}

#[test]
#[cfg(unix)]
fn browses_and_reads_a_worktree_through_the_ssh_command_boundary() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let ssh = mock_ssh(
        &home,
        r#"
        case "$command" in
            *xargs*) echo batch >>"${0%/*}/invocations" ;;
            *--no-index*--numstat*) echo single >>"${0%/*}/invocations" ;;
        esac
    "#,
    );
    check_worktree(&ssh, &home);
    assert_eq!(fs::read_to_string(home.join("invocations")).unwrap(), "batch\nbatch\n");
}

#[test]
#[cfg(unix)]
fn offers_to_publish_ssh_worktrees_without_remotes() {
    use crate::git::github::GitHubTarget;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    git(&root, &["init"]);
    let ssh = mock_ssh(&root, "");
    let SshVisit::Repository(repo, _) = ssh.visit(&root).unwrap() else {
        panic!("expected a worktree")
    };
    assert_eq!(repo.github_target().unwrap(), GitHubTarget::Publish);
    git(&root, &["remote", "add", "origin", "git@github.com:owner/app.git"]);
    assert_eq!(
        repo.github_target().unwrap(),
        GitHubTarget::Open("https://github.com/owner/app".into())
    );
}

#[test]
#[cfg(unix)]
fn reads_commit_checks_for_the_ssh_worktree_using_remote_gh() {
    use crate::{
        git::github::actions::{CiQuery, CiStatus, CiSummary},
        settings::CiScope,
    };

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    git(&root, &["init", "-b", "main"]);
    git(
        &root,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "--no-gpg-sign",
            "-m",
            "initial",
        ],
    );
    git(&root, &["remote", "add", "origin", "git@github.com:upstream/app.git"]);
    git(&root, &["remote", "set-url", "--push", "origin", "git@github.com:fork/app.git"]);
    git(&root, &["config", "branch.main.remote", "origin"]);
    git(&root, &["config", "branch.main.merge", "refs/heads/release"]);
    let ssh =
        mock_ssh(&root, r#"unset GH_TOKEN GITHUB_TOKEN; export PATH="${0%/*}:$PATH" ON_REMOTE=1"#);
    let SshVisit::Repository(repo, _) = ssh.visit(&root).unwrap() else {
        panic!("expected a worktree")
    };
    assert!(repo.sync_targets().unwrap().allows(SyncAction::Fetch));
    assert!(CiQuery::prepare(&repo, CiScope::Commits5, 0).unwrap().is_none());

    let workflows = root.join(".github/workflows");
    fs::create_dir_all(&workflows).unwrap();
    fs::write(workflows.join("ci.yml"), "").unwrap();
    let gh = root.join("gh");
    fs::write(
        &gh,
        r#"#!/bin/sh
set -eu
[ "$ON_REMOTE" = 1 ] && [ "$GH_HOST" = github.com ] || exit 1
[ "$1 $2 $3 $4" = 'api graphql --paginate -f' ]
[ "$7" = owner=fork ]
[ "$9" = name=app ]
if [ -f "${0%/*}/denied" ]; then
    echo 'gh: API rate limit exceeded (HTTP 403)' >&2
    exit 1
fi
printf '%s\n' '{"data":{"repository":{"object":{"statusCheckRollup":{"contexts":{"nodes":[{"__typename":"StatusContext","state":"SUCCESS"}]}}}}}}'
printf '%s\n' '{"data":{"repository":{"object":{"statusCheckRollup":{"contexts":{"nodes":[{"__typename":"StatusContext","state":"FAILURE"}]}}}}}}'
"#,
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    let query = CiQuery::prepare(&repo, CiScope::Commits5, 0).unwrap().unwrap();
    let head = repo.head_id().unwrap().unwrap();
    assert_eq!(query.commits()[0].id, head);
    assert_eq!(
        query.checks_url(&head),
        format!("https://github.com/fork/app/commit/{head}/checks")
    );
    // An SSH login may not have access to the remote desktop's keychain.
    let denied = root.join("denied");
    fs::write(&denied, "").unwrap();
    let curl = root.join("curl");
    fs::write(&curl, r#"#!/bin/sh
set -eu
[ "$1" = -q ] && [ "$ON_REMOTE" = 1 ] || exit 1
for url do :; done
case "$url" in
    https://api.github.com/repos/fork/app/commits/*/check-runs\?*)
        printf '%s' '{"total_count":1,"check_runs":[{"status":"completed","conclusion":"success"}]}|200' ;;
    https://api.github.com/repos/fork/app/commits/*/status\?*)
        printf '%s' '{"total_count":0,"statuses":[]}|200' ;;
    *) exit 1 ;;
esac
"#).unwrap();
    fs::set_permissions(&curl, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(query.checks(&head).unwrap().summary().unwrap().passed, 1);
    #[cfg(target_os = "macos")]
    {
        let response = fake_checks_relay(&root, "error Darwin relay");
        assert_eq!(query.checks(&head).unwrap().summary().unwrap().passed, 1);
        assert_eq!(response.join().unwrap(), format!("fork/app {head}\n"));

        fs::write(&curl, "#!/bin/sh\nprintf '%s' '{}|404'\n").unwrap();
        let response = fake_checks_relay(&root, "error Darwin relay");
        let error = query.checks(&head).unwrap_err();
        assert!(error.to_string().contains("Mac could not read GitHub checks"));
        response.join().unwrap();
    }
    fs::write(&curl, "#!/bin/sh\nprintf '%s' '{}|403'\n").unwrap();
    let error = query.checks(&head).unwrap_err();
    assert!(error.to_string().contains("on lab"));
    assert!(error.to_string().contains("quota exhausted"));

    // A second batch should not spend more anonymous requests, even on another SHA.
    fs::write(&curl, "#!/bin/sh\nexit 1\n").unwrap();
    let error = query.checks(&"a".repeat(40)).unwrap_err();
    assert!(error.to_string().contains("quota exhausted"));

    #[cfg(target_os = "macos")]
    {
        let response = fake_checks_relay(&root, r#"gitui-ci:"Empty""#);
        // A working authenticated gh takes precedence even when a relay is present.
        fs::remove_file(&denied).unwrap();
        assert_eq!(query.checks(&head).unwrap().summary().unwrap().total, 2);
        fs::write(&denied, "").unwrap();
        assert_eq!(query.checks(&head).unwrap(), crate::git::github::actions::CiChecks::Empty);
        assert_eq!(response.join().unwrap(), format!("fork/app {head}\n"));
    }

    // An absent or stale socket must not prevent normal SSH queries.
    fs::remove_file(denied).unwrap();
    assert_eq!(
        query.checks(&head).unwrap().summary(),
        Some(CiSummary { status: CiStatus::Failed, pending: false, passed: 1, total: 2 }),
    );
}

#[cfg(target_os = "macos")]
fn fake_checks_relay(root: &Path, reply: &'static str) -> std::thread::JoinHandle<String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;

    let dir = root.join(".config/gitui/ssh-checks");
    fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("socket");
    let listener = UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let mut request = String::new();
        BufReader::new(&client).read_line(&mut request).unwrap();
        writeln!(client, "{reply}").unwrap();
        fs::remove_file(socket).unwrap();
        request
    })
}

#[test]
#[cfg(unix)]
fn reports_git_discovery_errors_instead_of_browsing_the_worktree() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    git(&dir, &["init", "-q"]);
    let ssh = mock_ssh(
        &dir,
        "export GIT_TEST_ASSUME_DIFFERENT_OWNER=1 GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0=",
    );
    let Err(error) = ssh.visit(&dir) else { panic!("expected a repository discovery error") };
    assert!(format!("{error:#}").contains("dubious ownership"));
}

#[test]
#[cfg(unix)]
fn lists_changes_even_when_line_statistics_fail() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let worktree = home.join("repo");
    fs::create_dir(&worktree).unwrap();
    git(&worktree, &["init", "-q"]);
    for path in ["staged.txt", "untracked.txt"] {
        fs::write(worktree.join(path), "change\n").unwrap();
    }
    git(&worktree, &["add", "--", "staged.txt"]);
    let ssh = mock_ssh(&home, r#"case "$command" in *--numstat*) exit 72 ;; esac"#);
    let SshVisit::Repository(repo, _) = ssh.visit(&worktree).unwrap() else {
        panic!("expected a worktree")
    };
    let status = repo.status().unwrap();
    assert_eq!(status.changes.len(), 2);
    for (path, area) in [("staged.txt", Area::Staged), ("untracked.txt", Area::Untracked)] {
        assert!(status.changes.iter().any(|change| {
            change.file.path == Path::new(path)
                && change.area == area
                && change.file.stats.is_none()
        }));
    }
}

#[test]
fn ssh_command_deadline_does_not_wait_for_inherited_output() {
    let now = std::time::Instant::now();
    #[cfg(unix)]
    let mut command = crate::process::command("sh");
    #[cfg(unix)]
    command.args(["-c", "sleep 5; echo too-late"]);
    #[cfg(windows)]
    let mut command = crate::process::command("cmd.exe");
    #[cfg(windows)]
    command.args(["/d", "/c", "ping -n 6 127.0.0.1"]);
    let error = ssh_output(&mut command, Duration::from_millis(50)).unwrap_err();
    assert!(error.to_string().contains("timed out"));
    assert!(now.elapsed() < Duration::from_secs(3));
}

#[cfg(unix)]
fn check_worktree(ssh: &Connection, home: &Path) -> Repository {
    const WORKING: &str = "name ' $(false).txt";
    const STAGED: &str = "staged.txt";
    const UNTRACKED: &str = "untracked-新文件";
    const MULTILINE: &str = "untracked ' other\t\nfile";

    let worktree = home.join("repo ' with spaces%\n");
    let nested = worktree.join("nested");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir(home.join(".hidden")).unwrap();
    git(&worktree, &["init", "-q", "--initial-branch=main"]);
    git(&worktree, &["config", "core.autocrlf", "false"]);
    fs::write(worktree.join(WORKING), "before\n").unwrap();
    git(&worktree, &["add", "--", WORKING]);
    git(
        &worktree,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.org",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "initial",
        ],
    );
    fs::write(worktree.join(WORKING), "after\n").unwrap();
    fs::write(worktree.join(STAGED), "staged\n").unwrap();
    git(&worktree, &["add", "--", STAGED]);
    fs::write(worktree.join(UNTRACKED), "new\n").unwrap();
    fs::write(worktree.join(MULTILINE), "also new\n").unwrap();

    let SshVisit::Directory(directory) = ssh.visit(Path::new("~")).unwrap() else {
        panic!("expected a directory")
    };
    assert_eq!(directory.path, home);
    assert_eq!(directory.children, [home.join(".hidden"), worktree.clone()]);
    assert!(matches!(ssh.visit(Path::new("~/.hidden")).unwrap(), SshVisit::Directory(_)));
    let SshVisit::Repository(repo, initial) = directory.visit(&nested).unwrap() else {
        panic!("expected a worktree")
    };
    assert_eq!(repo.root(), worktree);
    assert_eq!(initial.branch, "main");
    assert_eq!(initial.changes.len(), 4);
    assert!(initial.changes.iter().any(|c| c.file.path == Path::new(MULTILINE)));
    assert!(initial.changes.iter().all(|c| c.file.stats.is_none()));
    assert!(!repo.same_location(&Repository::open(&worktree).unwrap()));
    let status = repo.status().unwrap();
    assert_eq!(status.branch, "main");
    assert_eq!(status.changes.len(), 4);
    for (path, area, line) in [
        (WORKING, Area::Working, "+after"),
        (STAGED, Area::Staged, "+staged"),
        (UNTRACKED, Area::Untracked, "+new"),
        (MULTILINE, Area::Untracked, "+also new"),
    ] {
        let change =
            status.changes.iter().find(|change| change.file.path == Path::new(path)).unwrap();
        assert_eq!(change.area, area);
        assert_eq!(change.file.stats.unwrap().additions, 1);
        assert!(repo.diff(change).unwrap().contains(line));
    }
    let commits = repo.recent_commits().unwrap();
    assert_eq!(commits.len(), 1);
    assert!(repo.locations().unwrap().iter().any(|group| {
        group.title == "Branches"
            && group
                .refs
                .iter()
                .any(|branch| branch.name == "main" && branch.points_to(&commits[0]))
    }));
    assert_eq!(repo.commit_files(&commits[0]).unwrap().len(), 1);
    assert!(repo.commit_diff(&commits[0], Path::new(WORKING)).unwrap().contains("+before"));
    assert!(repo.finish_history_rebase(true).is_err());
    let targets = repo.sync_targets().unwrap();
    assert!(!targets.allows(SyncAction::Push));
    assert!(repo.sync(SyncAction::Push, &targets).is_err());
    assert!(repo.status().unwrap() == status, "reading changed the index");
    assert!(directory.visit(&home.join("missing")).is_err());
    repo
}

#[test]
#[cfg(unix)]
fn clones_an_ssh_source_after_a_timed_out_attempt() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("example.git");
    let parent = temp.path().join("downloads");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&parent).unwrap();
    git(&source, &["init", "--bare", "-q"]);
    let source = format!("lab:{}", source.display());
    let result = source.parse::<SshClone>().unwrap().clone_into(
        &parent,
        r#"sh -c 'exec sleep 5' ssh"#,
        Duration::from_millis(250),
    );
    let Err(error) = result else { panic!("expected clone to time out") };
    assert!(error.to_string().contains("timed out"));
    assert!(fs::read_dir(&parent).unwrap().next().is_none());

    // Substitute a local shell for ssh; Git still speaks its upload-pack protocol.
    let repo = source
        .parse::<SshClone>()
        .unwrap()
        .clone_into(
            &parent,
            r#"sh -c 'for command do :; done; exec sh -c "$command"' ssh"#,
            CLONE_TIMEOUT,
        )
        .unwrap();
    assert!(repo.is_local());
    assert_eq!(repo.root(), parent.canonicalize().unwrap().join("example"));
    assert_eq!(fs::read_dir(&parent).unwrap().count(), 1);
}

#[test]
fn publishes_a_clone_before_opening_it() {
    let temp = tempfile::tempdir().unwrap();
    let checkout = temp.path().join("checkout");
    let destination = temp.path().join("项目");
    fs::create_dir(&checkout).unwrap();
    fs::write(checkout.join("file.txt"), "cloned").unwrap();

    publish_clone(&checkout, &destination).unwrap();

    assert!(!checkout.exists());
    assert_eq!(fs::read(destination.join("file.txt")).unwrap(), b"cloned");
}

#[cfg(windows)]
#[test]
fn refuses_ssh_clone_names_with_windows_path_syntax() {
    for name in [r"folder\escape", "drive:folder", "trailing.", "star*", "nul", "COM1.txt", "LPT²"]
    {
        assert!(format!("ssh://lab/{name}.git").parse::<SshClone>().is_err(), "{name}");
    }
}

#[test]
fn does_not_publish_a_clone_over_an_existing_directory() {
    let temp = tempfile::tempdir().unwrap();
    let checkout = temp.path().join("checkout");
    let destination = temp.path().join("destination");
    fs::create_dir(&checkout).unwrap();
    fs::create_dir(&destination).unwrap();
    fs::write(checkout.join("new.txt"), "new").unwrap();
    assert!(publish_clone(&checkout, &destination).is_err());
    assert!(checkout.join("new.txt").exists());
    assert!(fs::read_dir(destination).unwrap().next().is_none());
}
