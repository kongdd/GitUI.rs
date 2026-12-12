use std::{ffi::OsStr, fs, io::ErrorKind, path::Path};

use anyhow::{Context, Result, ensure};

use super::{Repository, WorktreeAction, WorktreeEntry, git_output_path};

impl Repository {
    pub fn move_worktree(&self, source: &Path, destination: &Path) -> Result<()> {
        let (entry, _) = self.checked_worktree(source, WorktreeAction::Move)?;
        let destination = self.root().join(destination);
        // Git interprets an existing directory as a parent, not as the requested path.
        ensure!(
            destination.symlink_metadata().is_err_and(|e| e.kind() == ErrorKind::NotFound),
            "Choose a new path that does not already exist."
        );
        let parent =
            destination.parent().context("Missing destination directory.")?.canonicalize()?;
        ensure!(
            !parent.starts_with(source) && !parent.starts_with(self.common_git_dir()?),
            "Cannot move a worktree into itself or Git metadata."
        );
        #[cfg(windows)]
        let source = entry.git_path;
        #[cfg(not(windows))]
        let source = entry.path;
        self.run([
            OsStr::new("worktree"),
            OsStr::new("move"),
            OsStr::new("--"),
            source.as_os_str(),
            crate::external_path(&destination).as_os_str(),
        ])?;
        Ok(())
    }

    pub fn repair_worktree(&self, path: &Path) -> Result<()> {
        let list = self.worktrees()?;
        let root = self.root().join(path).canonicalize()?;
        let admins = list.common_dir.join("worktrees");
        // Even with a path argument, Git checks every registered checkout. Never
        // let it rewrite a .git file now pointing at a different repository.
        let mut registered = false;
        for entry in list.entries.iter().filter(|e| !e.main && !e.available) {
            if !entry.path.try_exists()? {
                continue;
            }
            let pointer = WorktreeEntry::read_admin(&entry.path, false)?;
            ensure!(
                owned_pointer(&pointer, &admins)?,
                "Inspect the .git file at {} before repairing.",
                entry.path.display()
            );
            registered |= entry.path == root;
        }
        if registered {
            // The main repository moved. Use its backlinks, not the stale pointer.
            self.run(["worktree", "repair"])?;
        } else {
            let admin = WorktreeEntry::read_admin(&root, false)?.canonicalize()?;
            ensure!(
                admin.parent() == Some(&admins),
                "Choose a linked worktree belonging to this repository."
            );
            let old = admin.join(git_output_path(&fs::read(admin.join("gitdir"))?)?);
            ensure!(
                old.file_name() == Some(OsStr::new(".git")) && !old.try_exists()?,
                "The original worktree still exists or its registration is invalid."
            );
            self.run([
                OsStr::new("worktree"),
                OsStr::new("repair"),
                OsStr::new("--"),
                crate::external_path(&root).as_os_str(),
            ])?;
        }
        self.checked_worktree(&root, WorktreeAction::Open)?;
        Ok(())
    }
}

fn owned_pointer(pointer: &Path, admins: &Path) -> Result<bool> {
    if pointer.try_exists()? {
        return Ok(pointer.canonicalize()?.parent() == Some(admins));
    }
    let Some(parent) = pointer.parent() else { return Ok(false) };
    let Some(id) = pointer.file_name() else { return Ok(false) };
    Ok(parent.ends_with("worktrees") && admins.join(id).is_dir())
}
