use std::{
    ffi::OsStr,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result, ensure};

use super::{Repository, WorktreeEntry, git_output_path, prune::missing_path};

pub(super) const PREFIX: &str = "gitui-pruned-";
const RETENTION: Duration = Duration::from_secs(30 * 24 * 60 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeArchive {
    directory: PathBuf,
    checkout: PathBuf,
    head: String,
    modified: SystemTime,
}

impl WorktreeArchive {
    pub fn path(&self) -> &Path {
        &self.checkout
    }

    pub fn modified(&self) -> SystemTime {
        self.modified
    }

    pub fn expired(&self) -> bool {
        self.modified.elapsed().is_ok_and(|age| age >= RETENTION)
    }

    fn read(common: &Path, directory: PathBuf, modified: SystemTime) -> Result<Self> {
        for name in ["HEAD", "gitdir", "commondir"] {
            ensure!(directory.join(name).symlink_metadata()?.is_file(), "Invalid archive");
        }
        let owner = git_output_path(&fs::read(directory.join("commondir"))?)?;
        ensure!(directory.join(owner).canonicalize()? == common, "Foreign archive");
        let link = git_output_path(&fs::read(directory.join("gitdir"))?)?;
        ensure!(link.file_name() == Some(OsStr::new(".git")), "Invalid gitdir");
        // Relative backlinks are based on the original registration, not its archive.
        let id = directory.file_name().context("Missing worktree ID")?;
        let marker = common.join("worktrees").join(id).join(link);
        let checkout = missing_path(marker.parent().context("Invalid gitdir")?);
        let head = fs::read_to_string(directory.join("HEAD"))?;
        Ok(Self { directory, checkout, head, modified })
    }
}

pub(super) fn list(common: &Path) -> Result<Vec<WorktreeArchive>> {
    let mut archives = Vec::new();
    for batch in fs::read_dir(common)? {
        let batch = batch?;
        if !batch.file_name().as_encoded_bytes().starts_with(PREFIX.as_bytes())
            || !batch.file_type()?.is_dir()
        {
            continue;
        }
        let modified = batch.metadata()?.modified()?;
        for dir in fs::read_dir(batch.path())? {
            let dir = dir?;
            if dir.file_type()?.is_dir()
                && let Ok(archive) = WorktreeArchive::read(common, dir.path(), modified)
            {
                archives.push(archive);
            }
        }
    }
    archives.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.directory.cmp(&b.directory)));
    Ok(archives)
}

impl Repository {
    pub fn restore_worktree_archive(&self, archive: &WorktreeArchive) -> Result<()> {
        let list = self.worktrees()?;
        ensure!(list.archives.contains(archive), "Archive changed. Refresh and retry.");
        if let Some(branch) = archive.head.trim_end().strip_prefix("ref: refs/heads/") {
            ensure!(list.branch_available(branch), "Branch {branch} is already checked out.");
        }
        let admins = list.common_dir.join("worktrees");
        if !admins.try_exists()? {
            fs::create_dir(&admins)?;
        }
        ensure!(admins.symlink_metadata()?.is_dir(), "Invalid worktrees directory.");
        let target = admins.join(archive.directory.file_name().context("Missing worktree ID")?);
        ensure!(
            target.symlink_metadata().is_err_and(|e| e.kind() == ErrorKind::NotFound)
                && !list.entries.iter().any(|e| e.path == archive.checkout),
            "This worktree ID or path is already registered."
        );
        if archive.checkout.try_exists()? {
            let pointer = WorktreeEntry::read_admin(&archive.checkout, false)?;
            ensure!(
                missing_path(&pointer) == target,
                "The original path now belongs to another checkout."
            );
        }
        fs::rename(&archive.directory, target)?;
        remove_empty_batch(archive);
        Ok(())
    }

    pub fn trash_worktree_archives(
        &self,
        preview: &[WorktreeArchive],
        trash: impl Fn(&Path) -> Result<()>,
    ) -> Result<()> {
        let current = list(&self.common_git_dir()?)?;
        ensure!(
            !preview.is_empty() && preview.iter().all(|a| a.expired() && current.contains(a)),
            "Archive list changed. Review the expired archives again."
        );
        for archive in preview {
            trash(&archive.directory)?;
            remove_empty_batch(archive);
        }
        Ok(())
    }
}

fn remove_empty_batch(archive: &WorktreeArchive) {
    // Never remove siblings or unrecognized files in the same batch.
    if let Some(parent) = archive.directory.parent() {
        let _ = fs::remove_dir(parent);
    }
}
