use std::{
    collections::HashSet,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

use super::{HistoryOperation, Repository, git_output_path};

#[derive(Debug, PartialEq, Eq)]
pub struct PrunePlan {
    common: PathBuf,
    paths: Vec<PathBuf>,
    records: Vec<Registration>,
}

#[derive(Debug, PartialEq, Eq)]
struct Registration {
    admin: PathBuf,
    link: PathBuf,
    head: Vec<u8>,
}

impl PrunePlan {
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
}

impl Registration {
    fn checkout(&self) -> Result<PathBuf> {
        let marker = self.admin.join(&self.link);
        ensure!(marker.file_name() == Some(OsStr::new(".git")), "Invalid worktree backlink.");
        Ok(marker.parent().context("Invalid gitdir")?.to_owned())
    }

    fn verify(&self, dir: &Path) -> Result<()> {
        ensure!(
            dir.parent().context("Missing parent")?.symlink_metadata()?.is_dir()
                && dir.symlink_metadata()?.is_dir()
                && !dir.join("locked").try_exists()?
                && !dir.join("index.lock").try_exists()?
                && !dir.join("HEAD.lock").try_exists()?
                && HistoryOperation::in_dir(dir).is_none()
                && fs::read(dir.join("HEAD"))? == self.head
                && git_output_path(&fs::read(dir.join("gitdir"))?)? == self.link
                && !self.checkout()?.try_exists()?,
            "Worktree changed or has an unfinished Git operation. Review the list again."
        );
        Ok(())
    }
}

impl Repository {
    pub fn preview_worktree_prune(&self) -> Result<PrunePlan> {
        let common = self.common_git_dir()?;
        let mut paths = Vec::new();
        for entry in self.worktree_entries()?.into_iter().filter(|e| e.prunable && !e.locked) {
            ensure!(
                !entry.path.try_exists()?,
                "Inspect the existing directory before pruning: {}",
                entry.path.display()
            );
            if entry.branch.is_none() {
                self.check_retained_head(entry.head.as_deref().context("Missing worktree HEAD.")?)?;
            }
            paths.push(entry.path);
        }
        ensure!(!paths.is_empty(), "No missing worktrees to prune.");
        let mut expected = paths.iter().map(|path| missing_path(path)).collect::<HashSet<_>>();
        let admins = common.join("worktrees");
        ensure!(admins.symlink_metadata()?.is_dir(), "Invalid worktrees directory.");
        let mut records = Vec::new();
        for dir in fs::read_dir(admins)? {
            let dir = dir?;
            let admin = dir.path();
            if !dir.file_type()?.is_dir() || admin.join("locked").try_exists()? {
                continue;
            }
            let link = git_output_path(&fs::read(admin.join("gitdir"))?)?;
            if admin.join(&link).try_exists()? {
                continue;
            }
            let head = fs::read(admin.join("HEAD"))?;
            let record = Registration { admin, link, head };
            let checkout = missing_path(&record.checkout()?);
            ensure!(
                expected.remove(&checkout),
                "Unrecognized worktree registration. Refresh and retry."
            );
            record.verify(&record.admin)?;
            self.check_missing_index(&record.admin)?;
            records.push(record);
        }
        records.sort_by(|a, b| a.admin.cmp(&b.admin));
        ensure!(expected.is_empty(), "Worktree registrations changed. Refresh and retry.");
        Ok(PrunePlan { common, paths, records })
    }

    fn check_missing_index(&self, admin: &Path) -> Result<()> {
        if admin.join("index").try_exists()? {
            self.run([
                OsStr::new("--git-dir"),
                crate::external_path(admin).as_os_str(),
                OsStr::new("diff-index"),
                OsStr::new("--cached"),
                OsStr::new("--quiet"),
                OsStr::new("HEAD"),
                OsStr::new("--"),
            ])
            .context(
                "A missing worktree has staged changes or an unreadable index. Repair it first.",
            )?;
        }
        Ok(())
    }

    pub fn prune_worktrees(&self, plan: &PrunePlan) -> Result<()> {
        ensure!(
            &self.preview_worktree_prune()? == plan,
            "Worktree registrations changed. Review the prune list again."
        );
        // `git worktree prune` rescans every registration, including ones that
        // went missing after confirmation. Only detach the reviewed directories.
        let archive =
            tempfile::Builder::new().prefix("gitui-pruned-").tempdir_in(&plan.common)?.keep();
        for record in &plan.records {
            let target = archive.join(record.admin.file_name().context("Missing worktree ID")?);
            record.verify(&record.admin)?;
            fs::rename(&record.admin, &target)?;
            if let Err(error) = record.verify(&target) {
                if !record.admin.try_exists()? && fs::rename(&target, &record.admin).is_ok() {
                    return Err(error);
                }
                return Err(error.context(format!("Metadata retained at {}", target.display())));
            }
        }
        Ok(())
    }
}

// The checkout itself is missing. Resolve its parent to compare relative gitdir
// links with Git's absolute paths, including verbatim paths on Windows.
pub(super) fn missing_path(path: &Path) -> PathBuf {
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        && let Ok(dir) = parent.canonicalize()
    {
        return dir.join(name);
    }
    path.to_owned()
}
