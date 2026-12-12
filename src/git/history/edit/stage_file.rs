use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    path::Path,
};

use anyhow::{Context, Result, ensure};

use super::HistoryOperation;
use crate::git::{
    ChangedFile, CommitSummary, Repository, Status, file_pathspec, finish, git_output_path, text,
};

pub fn can_stage_commit_file(
    commit: Option<&CommitSummary>,
    head: Option<&str>,
    status: &Status,
    operation: Option<HistoryOperation>,
) -> bool {
    status.local_branch().is_some()
        && operation.is_none()
        && commit.is_some_and(|commit| head == Some(commit.id()) && commit.parents.len() == 1)
}

impl Repository {
    pub fn stage_commit_file(&self, id: &str, branch: &str, path: &Path) -> Result<()> {
        self.verify_history_target(id, Some(branch))?;
        let commit = self.commit_summary(id)?;
        let [parent] = commit.parents.as_slice() else {
            anyhow::bail!("Only commits with one parent can be edited this way.");
        };
        let file = commit
            .files
            .iter()
            .find(|file| file.path == path)
            .context("The file is not part of this commit.")?;

        // Keep the real index and worktree untouched. Moving HEAD makes the file staged.
        let tree =
            self.with_temporary_index(|index| self.tree_without_file(id, parent, file, index))?;
        let sign = self.sign_rewritten_commits()?;
        let replacement = self.rewrite_commit(id, &HashMap::new(), None, Some(&tree), sign)?;
        self.verify_history_target(id, Some(branch))?;
        self.run([
            "update-ref",
            "-m",
            "move committed file to staged",
            &format!("refs/heads/{branch}"),
            &replacement,
            id,
        ])?;
        Ok(())
    }

    fn tree_without_file(
        &self,
        id: &str,
        parent: &str,
        file: &ChangedFile,
        index: &Path,
    ) -> Result<String> {
        self.run_with_index(index, ["read-tree", id].map(OsStr::new))?;
        let source = format!("--source={parent}");
        let paths = file.paths().map(file_pathspec).collect::<Result<Vec<_>>>()?;
        let args = [
            "--no-literal-pathspecs",
            "restore",
            "--staged",
            "--ignore-skip-worktree-bits",
            &source,
            "--",
        ]
        .map(OsStr::new)
        .into_iter()
        .chain(paths.iter().map(|path| path.as_os_str()));
        self.run_with_index(index, args)?;
        let tree =
            text(&self.run_with_index(index, [OsStr::new("write-tree")])?).trim_end().to_owned();
        let changed = self.run([
            "diff-tree",
            "--ignore-submodules=none",
            "--no-renames",
            "--name-only",
            "-r",
            "-z",
            id,
            &tree,
            "--",
        ])?;
        let changed: HashSet<_> =
            changed.split(|&byte| byte == 0).filter(|path| !path.is_empty()).collect();
        let expected = file.paths().map(|path| path.as_os_str().as_encoded_bytes()).collect();
        ensure!(changed == expected, "Moving this file would also change other committed paths.");
        Ok(tree)
    }

    fn run_with_index<'a>(
        &self,
        index: &Path,
        args: impl IntoIterator<Item = &'a OsStr>,
    ) -> Result<Vec<u8>> {
        let args = ["-c", "core.splitIndex=false"].map(OsStr::new).into_iter().chain(args);
        finish(self.output_with(args, None, &[("GIT_INDEX_FILE", index.as_os_str())])?, false)
    }

    fn with_temporary_index<T>(&self, work: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
        if let Some(ssh) = &self.ssh {
            let dir =
                git_output_path(&ssh.worktree_output(self.root(), &[], "mktemp -d", None)?)?;
            let result = work(&dir.join("index"));
            let _ = ssh.worktree_output(
                self.root(),
                &[dir.as_os_str()],
                r#"rm -f -- "$1/index" "$1/index.lock"; rmdir -- "$1""#,
                None,
            );
            result
        } else {
            let dir = tempfile::tempdir()?;
            work(&dir.path().join("index"))
        }
    }
}
