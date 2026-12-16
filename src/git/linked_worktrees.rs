use std::{
    ffi::OsStr,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

use super::{Repository, git_output_path, git_path, history::HistoryOperation, text};

mod archive;
mod maintenance;
mod prune;
pub use archive::WorktreeArchive;
pub use prune::PrunePlan;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeList {
    pub common_dir: PathBuf,
    pub entries: Vec<WorktreeEntry>,
    pub archives: Vec<WorktreeArchive>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeEntry {
    pub path: PathBuf,
    #[cfg(windows)]
    git_path: PathBuf,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub main: bool,
    pub bare: bool,
    pub locked: bool,
    pub prunable: bool,
    pub available: bool,
    operation: Option<HistoryOperation>,
    reserved_branch: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorktreeAction {
    Open,
    Lock,
    Unlock,
    Remove,
    Move,
}

#[derive(Clone, Copy, Debug)]
pub enum WorktreeCheckout<'a> {
    Existing(&'a str),
    New { branch: &'a str, start: &'a str },
    Detached(&'a str),
}

#[derive(Debug)]
pub struct AddedWorktree {
    pub path: PathBuf,
    pub warning: Option<anyhow::Error>,
}

impl WorktreeEntry {
    pub fn actions(&self, current: bool) -> Vec<WorktreeAction> {
        use WorktreeAction::*;

        let mut actions = Vec::new();
        if self.available {
            if !current {
                actions.push(Open);
            }
            if !self.main {
                actions.push(if self.locked { Unlock } else { Lock });
                if !current && !self.locked && self.operation.is_none() {
                    actions.extend([Remove, Move]);
                }
            }
        }
        actions
    }

    fn load_state(&mut self, common_dir: &Path) -> Result<()> {
        ensure!(!self.bare && !self.prunable, "This worktree is unavailable.");
        let admin = self.admin_dir(common_dir)?;
        self.operation = HistoryOperation::in_dir(&admin);
        // During rebase HEAD is detached, but Git still reserves the original branch.
        if self.operation == Some(HistoryOperation::Rebase) {
            self.reserved_branch = ["rebase-merge/head-name", "rebase-apply/head-name"]
                .iter()
                .find_map(|name| fs::read_to_string(admin.join(name)).ok())
                .and_then(|head| head.trim_end().strip_prefix("refs/heads/").map(str::to_owned));
        }
        self.available = true;
        Ok(())
    }

    fn read_admin(root: &Path, main: bool) -> Result<PathBuf> {
        let marker = root.join(".git");
        let kind = marker.symlink_metadata()?.file_type();
        if main && kind.is_dir() {
            return Ok(marker);
        }
        ensure!(kind.is_file(), "Expected a .git file at {}", marker.display());
        let bytes = fs::read(&marker)?;
        let path = bytes.strip_prefix(b"gitdir: ").context("Invalid .git file")?;
        Ok(root.join(git_output_path(path)?))
    }

    fn admin_dir(&self, common_dir: &Path) -> Result<PathBuf> {
        let admin = Self::read_admin(&self.path, self.main)?.canonicalize()?;
        if self.main {
            ensure!(admin == common_dir, "The main worktree belongs to another repository.");
        } else {
            ensure!(
                admin.parent() == Some(&common_dir.join("worktrees")),
                "Invalid worktree directory."
            );
            let backlink = git_output_path(&fs::read(admin.join("gitdir"))?)?;
            ensure!(
                admin.join(backlink).canonicalize()? == self.path.join(".git").canonicalize()?,
                "The Git metadata does not point back to this worktree: {}",
                self.path.display()
            );
        }
        Ok(admin)
    }
}

impl WorktreeList {
    pub fn branch_available(&self, branch: &str) -> bool {
        !self.occupied_branches().any(|name| name == branch)
    }

    pub fn occupied_branches(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().flat_map(|entry| {
            entry.branch.as_deref().into_iter().chain(entry.reserved_branch.as_deref())
        })
    }
}

impl Repository {
    pub(super) fn common_git_dir(&self) -> Result<PathBuf> {
        self.local_root()?;
        let path = self.run(["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
        Ok(git_output_path(&path)?.canonicalize()?)
    }

    fn worktree_entries(&self) -> Result<Vec<WorktreeEntry>> {
        parse_entries(&self.run(["worktree", "list", "--porcelain", "-z"])?)
    }

    pub fn worktrees(&self) -> Result<WorktreeList> {
        let common_dir = self.common_git_dir()?;
        let mut entries = self.worktree_entries()?;
        for entry in &mut entries {
            // Keep broken rows visible but inactive. Actions report the exact error.
            let _ = entry.load_state(&common_dir);
        }
        let archives = archive::list(&common_dir)?;
        Ok(WorktreeList { common_dir, entries, archives })
    }

    pub fn worktree_branches(&self) -> Result<Vec<String>> {
        // A detached HEAD can still reserve branches during a rebase or bisect.
        // update-ref does not enforce these reservations like branch -D does.
        let reservations = self.branch_reservations()?;
        let mut branches: Vec<_> =
            self.worktree_entries()?.into_iter().filter_map(|entry| entry.branch).collect();
        branches.extend(
            reservations
                .lines()
                .filter_map(|line| line.strip_prefix("refs/heads/").map(str::to_owned)),
        );
        branches.sort_unstable();
        branches.dedup();
        Ok(branches)
    }

    fn branch_reservations(&self) -> Result<String> {
        let markers = [
            "rebase-merge/head-name",
            "rebase-apply/head-name",
            "rebase-merge/update-refs",
            "BISECT_START",
        ];
        if let Some(ssh) = &self.ssh {
            let script = r#"
common=$(git rev-parse --git-common-dir && printf .) || exit
common=${common%??}
for dir in "$common" "$common"/worktrees/*; do
    for marker do
        file=$dir/$marker
        [ -f "$file" ] || continue
        if [ "$marker" = BISECT_START ]; then printf 'refs/heads/'; fi
        cat "$file" || exit
        printf '\n'
    done
done
"#;
            return Ok(text(&ssh.worktree_output(
                self.root(),
                &markers.map(OsStr::new),
                script,
                None,
            )?));
        }
        let common = self.common_git_dir()?;
        let mut contents = String::new();
        let mut read = |dir: &Path| -> Result<()> {
            for marker in markers {
                let path = dir.join(marker);
                if path.try_exists()? {
                    if marker == "BISECT_START" {
                        contents.push_str("refs/heads/");
                    }
                    contents.push_str(&fs::read_to_string(path)?);
                    contents.push('\n');
                }
            }
            Ok(())
        };
        read(&common)?;
        let linked = common.join("worktrees");
        if linked.try_exists()? {
            for entry in fs::read_dir(linked)? {
                let entry = entry?;
                if entry.file_type()?.is_dir() {
                    read(&entry.path())?;
                }
            }
        }
        Ok(contents)
    }

    pub fn add_worktree(
        &self,
        path: &Path,
        checkout: WorktreeCheckout<'_>,
    ) -> Result<AddedWorktree> {
        let root = self.local_root()?;
        ensure!(!path.as_os_str().is_empty(), "Enter a worktree path.");
        let target_path = root.join(path);
        let had_git_marker = target_path.is_dir() && target_path.join(".git").try_exists()?;
        let mut args: Vec<&OsStr> =
            ["worktree", "add", "--no-guess-remote"].into_iter().map(OsStr::new).collect();
        let commit;
        let target = match checkout {
            WorktreeCheckout::Existing(branch) => {
                self.check_worktree_branch(branch)?;
                self.run(["show-ref", "--verify", "--", &format!("refs/heads/{branch}")])?;
                branch
            }
            WorktreeCheckout::New { branch, start } => {
                self.check_worktree_branch(branch)?;
                args.extend([OsStr::new("-b"), OsStr::new(branch)]);
                commit = self.worktree_start(start)?;
                &commit
            }
            WorktreeCheckout::Detached(start) => {
                args.push(OsStr::new("--detach"));
                commit = self.worktree_start(start)?;
                &commit
            }
        };
        let argument = crate::external_path(path);
        args.extend([OsStr::new("--"), argument.as_os_str(), OsStr::new(target)]);
        let warning = match self.run(args) {
            Ok(_) => None,
            Err(error) => {
                // A failing post-checkout hook can leave a registered, usable worktree.
                if had_git_marker || !self.new_worktree_registered(&target_path) {
                    return Err(error);
                }
                Some(error)
            }
        };
        Ok(AddedWorktree { path: target_path, warning })
    }

    fn checked_worktree(
        &self,
        path: &Path,
        action: WorktreeAction,
    ) -> Result<(WorktreeEntry, Self)> {
        let common_dir = self.common_git_dir()?;
        let mut entry = self
            .worktree_entries()?
            .into_iter()
            .find(|entry| entry.path == path)
            .context("This worktree is no longer registered.")?;
        entry.load_state(&common_dir)?;
        ensure!(
            entry.actions(path == self.root()).contains(&action),
            "This worktree action is no longer available."
        );
        let target = Self::open(path)?;
        ensure!(
            target.root() == path && target.common_git_dir()? == common_dir,
            "The directory no longer belongs to this repository: {}",
            path.display()
        );
        Ok((entry, target))
    }

    pub fn act_on_worktree(&self, path: &Path, action: WorktreeAction) -> Result<()> {
        let (entry, target) = self.checked_worktree(path, action)?;
        let command = match action {
            WorktreeAction::Open => return Ok(()),
            WorktreeAction::Move => anyhow::bail!("Choose a destination to move the worktree."),
            WorktreeAction::Lock => "lock",
            WorktreeAction::Unlock => "unlock",
            WorktreeAction::Remove => {
                target.check_worktree_removal(entry.branch.is_none())?;
                "remove"
            }
        };
        #[cfg(windows)]
        let path = &entry.git_path;
        self.run([
            OsStr::new("worktree"),
            OsStr::new(command),
            OsStr::new("--"),
            path.as_os_str(),
        ])?;
        Ok(())
    }

    fn new_worktree_registered(&self, path: &Path) -> bool {
        path.canonicalize()
            .is_ok_and(|path| self.act_on_worktree(&path, WorktreeAction::Open).is_ok())
    }

    fn check_worktree_removal(&self, detached: bool) -> Result<()> {
        // Git's own status check can omit ignored and untracked files.
        ensure!(
            self.run(["ls-files", "--others", "--directory", "--no-empty-directory", "-z"])?
                .is_empty(),
            "This worktree contains untracked or ignored files. Move or remove them first."
        );
        let index = self.run(["ls-files", "-v", "-z"])?;
        for entry in index.split(|byte| *byte == 0) {
            if let [flag, b' ', path @ ..] = entry
                && (*flag == b'S' || flag.is_ascii_lowercase())
            {
                let path = git_path(path)?;
                match fs::symlink_metadata(self.root().join(&path)) {
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                    Ok(_) => anyhow::bail!(
                        "Git may hide edits to {}. Clear its skip-worktree or assume-unchanged flag before removing this worktree.",
                        path.display()
                    ),
                }
            }
        }
        if detached {
            self.check_retained_head("HEAD")?;
        }
        ensure!(
            self.history_operation()?.is_none(),
            "Finish or abort the Git operation before removing this worktree."
        );
        Ok(())
    }

    fn check_retained_head(&self, head: &str) -> Result<()> {
        let refs = self.run([
            "for-each-ref",
            &format!("--contains={head}"),
            "--count=1",
            "--format=%(refname)",
            "refs/heads",
            "refs/tags",
            "refs/remotes",
        ])?;
        ensure!(
            !refs.is_empty(),
            "Detached HEAD has commits not reachable from a branch or tag. Create a branch at its HEAD before removing this worktree."
        );
        Ok(())
    }

    fn check_worktree_branch(&self, branch: &str) -> Result<()> {
        ensure!(branch != "HEAD" && !branch.starts_with('-'), "Invalid branch name: {branch}");
        self.run(["check-ref-format", &format!("refs/heads/{branch}")])
            .with_context(|| format!("Invalid branch name: {branch}"))?;
        Ok(())
    }

    fn worktree_start(&self, rev: &str) -> Result<String> {
        let rev = format!("{rev}^{{commit}}");
        let bytes = self.run(["rev-parse", "--verify", "--end-of-options", &rev])?;
        Ok(text(&bytes).trim_end().to_owned())
    }
}

fn parse_entries(bytes: &[u8]) -> Result<Vec<WorktreeEntry>> {
    let mut entries = Vec::new();
    let mut fields = bytes.split(|byte| *byte == 0);
    while let Some(path) = fields.next().filter(|line| !line.is_empty()) {
        let path = git_path(path.strip_prefix(b"worktree ").context("Invalid worktree record")?)?;
        let mut entry = WorktreeEntry {
            #[cfg(windows)]
            path: path.canonicalize().unwrap_or_else(|_| prune::missing_path(&path)),
            #[cfg(windows)]
            git_path: path,
            #[cfg(not(windows))]
            path,
            branch: None,
            head: None,
            main: entries.is_empty(),
            bare: false,
            locked: false,
            prunable: false,
            available: false,
            operation: None,
            reserved_branch: None,
        };
        for field in fields.by_ref().take_while(|field| !field.is_empty()) {
            let split = field.iter().position(|byte| *byte == b' ').unwrap_or(field.len());
            let (key, rest) = field.split_at(split);
            let value = rest.get(1..).unwrap_or_default();
            match key {
                b"branch" => {
                    entry.branch = Some(text(value.strip_prefix(b"refs/heads/").unwrap_or(value)))
                }
                b"HEAD" if value.iter().any(|byte| *byte != b'0') => entry.head = Some(text(value)),
                b"bare" => entry.bare = true,
                b"locked" => entry.locked = true,
                b"prunable" => entry.prunable = true,
                _ => {}
            }
        }
        entries.push(entry);
    }
    Ok(entries)
}
