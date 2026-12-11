use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

use super::{Area, Change, RemovalAction, Repository};

pub struct RemovalPlan {
    repo: Repository,
    action: RemovalAction,
    changes: Vec<Change>,
    files: Vec<(PathBuf, FileState)>,
}

#[derive(PartialEq)]
enum FileState {
    Missing,
    Link(PathBuf),
    File(fs::Permissions, [u8; 32]),
    Remote(OsString),
}

fn local_file_state(root: &Path, relative: &Path) -> Result<FileState> {
    // Git may report a tracked child as deleted after its parent was replaced by a symlink.
    for parent in relative.ancestors().skip(1).filter(|p| !p.as_os_str().is_empty()) {
        match root.join(parent).symlink_metadata() {
            Ok(meta) => ensure!(
                meta.is_dir() && !meta.is_symlink(),
                "Not a directory: {}",
                parent.display()
            ),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    let path = root.join(relative);
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(FileState::Missing),
        Err(error) => return Err(error.into()),
    };
    if metadata.is_symlink() {
        return Ok(FileState::Link(fs::read_link(path)?));
    }
    ensure!(metadata.is_file(), "Refusing to discard a directory or special file");
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(FileState::File(metadata.permissions(), hash.finalize().into()))
}

impl Repository {
    pub fn prepare_discard(&self, changes: &[Change]) -> Result<RemovalPlan> {
        self.prepare_removal(RemovalAction::Discard, changes)
    }

    pub fn prepare_delete(&self, changes: &[Change]) -> Result<RemovalPlan> {
        self.prepare_removal(RemovalAction::Delete, changes)
    }

    pub fn prepare_removal(
        &self,
        action: RemovalAction,
        changes: &[Change],
    ) -> Result<RemovalPlan> {
        Ok(RemovalPlan {
            repo: self.clone(),
            action,
            changes: changes.to_vec(),
            files: self.removal_files(action, changes)?,
        })
    }

    fn removal_files(
        &self,
        action: RemovalAction,
        changes: &[Change],
    ) -> Result<Vec<(PathBuf, FileState)>> {
        ensure!(!changes.is_empty(), "No files selected");
        let area = match action {
            RemovalAction::Discard => Area::Working,
            RemovalAction::Delete => Area::Untracked,
        };
        let current = self.paths_in(area)?;
        let mut files = Vec::with_capacity(changes.len());
        for change in changes {
            let path = &change.file.path;
            ensure!(
                change.area == area && current.get(path) == Some(&change.file.old_path),
                "{} changed. Refresh and try again.",
                path.display()
            );
            for path in change.file.paths() {
                let state = self
                    .file_state(path)
                    .with_context(|| format!("Inspecting {}", path.display()))?;
                ensure!(
                    action != RemovalAction::Delete || state != FileState::Missing,
                    "{} is missing. Refresh and try again.",
                    path.display()
                );
                files.push((path.to_owned(), state));
            }
        }
        Ok(files)
    }

    fn file_state(&self, path: &Path) -> Result<FileState> {
        if self.is_local() {
            return local_file_state(self.root(), path);
        }
        Ok(self.remote_file_state(path)?.map_or(FileState::Missing, FileState::Remote))
    }
}

impl RemovalPlan {
    pub fn apply(self, trash: impl Fn(&Path) -> Result<()>) -> Result<()> {
        ensure!(
            self.repo.removal_files(self.action, &self.changes)? == self.files,
            "Files changed. Refresh and try again."
        );
        for (index, (path, state)) in self.files.iter().enumerate() {
            if let Err(error) = self.apply_file(path, state, &trash) {
                if index == 0 {
                    return Err(error);
                }
                let completed = self.files[..index]
                    .iter()
                    .map(|(path, _)| format!("{path:?}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(error)
                    .context(format!("Completed {index} before failure: {completed}"));
            }
        }
        Ok(())
    }

    fn apply_file(
        &self,
        path: &Path,
        state: &FileState,
        trash: &impl Fn(&Path) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            self.repo.file_state(path)? == *state,
            "{} changed. Refresh and try again.",
            path.display()
        );
        match state {
            FileState::Missing => {}
            FileState::Remote(state) => self.repo.trash_remote_file(path, state)?,
            _ => trash(&self.repo.root().join(path))
                .with_context(|| format!("Moving {} to Trash", path.display()))?,
        }
        if self.action == RemovalAction::Discard {
            // Without --force, a save that recreates the path wins.
            self.repo
                .run([
                    "checkout-index".as_ref(),
                    "--ignore-skip-worktree-bits".as_ref(),
                    "--".as_ref(),
                    path.as_os_str(),
                ])
                .with_context(|| {
                    format!(
                        "Could not restore {} from the index; check the working tree and Trash",
                        path.display()
                    )
                })?;
        }
        Ok(())
    }
}
