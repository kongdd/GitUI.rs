use std::{
    collections::HashMap,
    io::{Seek, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

use super::{Area, Change, IndexAction, Repository, file_pathspec, finish};

impl Repository {
    pub fn change_index(&self, change: &Change) -> Result<()> {
        self.change_index_batch(std::slice::from_ref(change))
    }

    pub fn change_index_batch(&self, changes: &[Change]) -> Result<()> {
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

    pub fn delete_untracked(
        &self,
        changes: &[Change],
        trash: impl Fn(&Path) -> Result<()>,
    ) -> Result<()> {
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
            paths.push(path.as_path());
        }
        if !self.is_local() {
            let states = paths
                .iter()
                .map(|path| {
                    self.remote_file_state(path)?.context("Files changed. Refresh and try again.")
                })
                .collect::<Result<Vec<_>>>()?;
            for (path, state) in paths.into_iter().zip(states) {
                self.trash_remote_file(path, &state)?;
            }
            return Ok(());
        }

        let paths = paths
            .into_iter()
            .map(|path| {
                let path = self.root().join(path);
                let metadata = path
                    .symlink_metadata()
                    .with_context(|| format!("Inspecting {}", path.display()))?;
                ensure!(!metadata.is_dir(), "Refusing to delete a directory: {}", path.display());
                Ok(path)
            })
            .collect::<Result<Vec<_>>>()?;
        for path in paths {
            trash(&path).with_context(|| format!("Could not move {} to Trash", path.display()))?;
        }
        Ok(())
    }

    pub(super) fn paths_in(&self, area: Area) -> Result<HashMap<PathBuf, Option<PathBuf>>> {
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
            paths.write_all(file_pathspec(path)?.as_encoded_bytes())?;
            paths.write_all(b"\0")?;
        }
        paths.rewind()?;
        let args = ["--no-literal-pathspecs"]
            .into_iter()
            .chain(args.iter().copied())
            .chain(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        finish(self.output_with(args, Some(paths), &[])?, false)?;
        Ok(())
    }
}
