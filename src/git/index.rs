use std::{
    collections::HashMap,
    io::{Seek, Write},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

use super::{Area, Change, IndexAction, Repository, file_pathspec, finish, git_command};

impl Repository {
    pub fn change_index(&self, change: &Change) -> Result<()> {
        self.change_index_batch(std::slice::from_ref(change))
    }

    pub fn change_index_batch(&self, changes: &[Change]) -> Result<()> {
        self.local_root()?;
        let action =
            changes.first().and_then(Change::action).context("No eligible index changes")?;
        ensure!(
            changes.iter().all(|change| change.action() == Some(action)),
            "Select changes with the same index action"
        );
        let args: &[&str] = match action {
            IndexAction::Stage => &["add"],
            IndexAction::Unstage if self.has_head()? => &["restore", "--staged"],
            IndexAction::Unstage => &["rm", "--cached", "-f"],
        };
        self.run_on_changes(args, changes)
    }

    pub fn discard_changes(&self, changes: &[Change]) -> Result<()> {
        self.local_root()?;
        let working = self.paths_in(Area::Working)?;
        for change in changes {
            let path = &change.file.path;
            ensure!(
                change.area == Area::Working && working.get(path) == Some(&change.file.old_path),
                "{} is no longer an unstaged tracked change. Refresh and try again.",
                path.display()
            );
            for path in change.file.paths() {
                ensure!(
                    !self.root().join(path).symlink_metadata().is_ok_and(|meta| meta.is_dir()),
                    "Refusing to discard a directory: {}",
                    path.display()
                );
            }
        }
        self.run_on_changes(&["restore", "--worktree", "--no-recurse-submodules"], changes)
    }

    pub fn delete_untracked(
        &self,
        changes: &[Change],
        trash: impl Fn(&Path) -> Result<()>,
    ) -> Result<()> {
        let root = self.local_root()?;
        ensure!(!changes.is_empty(), "No files selected");
        let untracked = self.paths_in(Area::Untracked)?;
        let mut paths = Vec::with_capacity(changes.len());
        for change in changes {
            let path = &change.file.path;
            ensure!(
                change.area == Area::Untracked && untracked.contains_key(path),
                "{} is no longer untracked. Refresh and try again.",
                path.display()
            );
            let path = root.join(path);
            let metadata = path
                .symlink_metadata()
                .with_context(|| format!("Inspecting {}", path.display()))?;
            ensure!(!metadata.is_dir(), "Refusing to delete a directory: {}", path.display());
            paths.push(path);
        }
        for path in paths {
            trash(&path).with_context(|| format!("Could not move {} to Trash", path.display()))?;
        }
        Ok(())
    }

    fn paths_in(&self, area: Area) -> Result<HashMap<PathBuf, Option<PathBuf>>> {
        Ok(self
            .changes()?
            .into_iter()
            .filter(|change| change.area == area)
            .map(|change| (change.file.path, change.file.old_path))
            .collect())
    }

    fn run_on_changes(&self, args: &[&str], changes: &[Change]) -> Result<()> {
        ensure!(!changes.is_empty(), "No files selected");
        let mut paths = tempfile::tempfile()?;
        for path in changes.iter().flat_map(|change| change.file.paths()) {
            paths.write_all(file_pathspec(path).as_bytes())?;
            paths.write_all(b"\0")?;
        }
        paths.rewind()?;
        let output = git_command(self.root())
            .arg("--no-literal-pathspecs")
            .args(args)
            .args(["--pathspec-from-file=-", "--pathspec-file-nul"])
            .stdin(paths)
            .output()
            .context("Could not run Git")?;
        finish(output, false)?;
        Ok(())
    }
}
