use std::{ffi::OsString, fs::File, io::Read, path::Path, process::Stdio};

use super::{Area, Change, ChangedFile, CommitSummary, Repository, git_command};

#[derive(Clone, Copy)]
pub enum ChangeSide {
    Before,
    After,
}

impl ChangeSide {
    pub fn path(self, file: &ChangedFile) -> &Path {
        match self {
            Self::Before => file.old_path.as_deref().unwrap_or(&file.path),
            Self::After => &file.path,
        }
    }
}

impl Repository {
    pub fn change_contents(
        &self,
        change: &Change,
        side: ChangeSide,
        limit: u64,
    ) -> Option<Vec<u8>> {
        use ChangeSide::{After, Before};

        let path = side.path(&change.file);
        match (side, change.area, change.file.code) {
            (_, Area::Conflicted, _) | (Before, Area::Untracked, _) => None,
            (Before, _, 'A') | (After, _, 'D') => None,
            (Before, Area::Staged, _) => self.read_blob("HEAD:", path, limit),
            (Before, Area::Working, _) | (After, Area::Staged, _) => {
                self.read_blob(":0:", path, limit)
            }
            (After, Area::Working | Area::Untracked, _) => {
                if self.is_local() {
                    read_worktree(self.root(), path, limit)
                } else {
                    self.read_remote_file(path, limit)
                }
            }
        }
    }

    pub fn revision_contents(
        &self,
        base: Option<&CommitSummary>,
        head: &CommitSummary,
        file: &ChangedFile,
        side: ChangeSide,
        limit: u64,
    ) -> Option<Vec<u8>> {
        let rev = match (side, file.code) {
            (ChangeSide::Before, 'A') | (ChangeSide::After, 'D') => return None,
            (ChangeSide::Before, _) => match base {
                Some(commit) => commit.id(),
                None => head.parents.first()?,
            },
            (ChangeSide::After, _) => head.id(),
        };
        self.read_blob(&format!("{rev}:"), side.path(file), limit)
    }

    fn read_blob(&self, source: &str, path: &Path, limit: u64) -> Option<Vec<u8>> {
        let mut object = OsString::from(source);
        object.push(path);
        let args = ["cat-file".into(), "blob".into(), object];
        if let Some(ssh) = &self.ssh {
            let bytes = ssh.git_limited(self.root(), args, limit.saturating_add(1)).ok()?;
            return (bytes.len() as u64 <= limit).then_some(bytes);
        }
        let mut git = git_command(self.root())
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let bytes = read_limited(git.stdout.take().unwrap(), limit);
        if bytes.is_none() {
            let _ = git.kill();
        }
        git.wait().ok()?.success().then_some(bytes).flatten()
    }
}

fn read_worktree(root: &Path, path: &Path, limit: u64) -> Option<Vec<u8>> {
    let path = root.join(path);
    if !path.symlink_metadata().ok()?.is_file() || !path.canonicalize().ok()?.starts_with(root) {
        return None;
    }
    read_limited(File::open(path).ok()?, limit)
}

fn read_limited(source: impl Read, limit: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    source.take(limit.saturating_add(1)).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}
