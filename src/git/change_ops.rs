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
        self.prepare_delete(changes)?.apply(trash)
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
