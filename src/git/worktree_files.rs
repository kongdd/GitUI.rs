use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

use super::{Repository, git_os_str};

const READ_COMMAND: &str = include_str!("ssh/worktree.sh");
const TRASH_COMMAND: &str = include_str!("ssh/trash.py");

pub struct RemoteTrashEntry {
    id: OsString,
    path: PathBuf,
}

impl RemoteTrashEntry {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn id(&self) -> &OsStr {
        &self.id
    }
}

impl Repository {
    pub fn remote_trash_entries(&self) -> Result<Vec<RemoteTrashEntry>> {
        let output = self.remote_trash_command(&[OsStr::new("list")])?;
        if output.is_empty() {
            return Ok(Vec::new());
        }
        let data = output.strip_suffix(b"\0").context("Invalid SSH Trash listing")?;
        let mut fields = data.split(|&byte| byte == 0);
        let mut entries = Vec::new();
        while let Some(id) = fields.next() {
            let path = fields.next().context("Invalid SSH Trash entry")?;
            entries.push(RemoteTrashEntry {
                id: git_os_str(id)?.to_owned(),
                path: PathBuf::from(git_os_str(path)?),
            });
        }
        Ok(entries)
    }

    pub fn restore_remote_trash(&self, entry: &RemoteTrashEntry) -> Result<()> {
        self.remote_trash_command(&[OsStr::new("restore"), entry.id(), entry.path().as_os_str()])
            .with_context(|| format!("Restoring {} from SSH Trash", entry.path().display()))?;
        Ok(())
    }

    pub(super) fn remote_file_state(&self, path: &Path) -> Result<Option<OsString>> {
        let state = self
            .remote_trash_command(&[OsStr::new("state"), path.as_os_str()])
            .with_context(|| format!("Inspecting {}", path.display()))?;
        match state.as_slice() {
            b"M" => Ok(None),
            [b'F' | b'L', ..] => Ok(Some(git_os_str(&state)?.to_owned())),
            _ => anyhow::bail!("Invalid remote file state"),
        }
    }

    pub(super) fn trash_remote_file(&self, path: &Path, state: &OsStr) -> Result<()> {
        self.remote_trash_command(&[OsStr::new("trash"), path.as_os_str(), state])
            .with_context(|| format!("Moving {} to remote GitUI Trash", path.display()))?;
        Ok(())
    }

    pub(super) fn read_remote_file(&self, path: &Path, limit: u64) -> Option<Vec<u8>> {
        let count = limit.saturating_add(1).to_string();
        let ssh = self.ssh.as_ref()?;
        let args = [path.as_os_str(), OsStr::new(&count)];
        let bytes = ssh.worktree_output(self.root(), &args, READ_COMMAND, None).ok()?;
        (bytes.len() as u64 <= limit).then_some(bytes)
    }

    fn remote_trash_command(&self, args: &[&OsStr]) -> Result<Vec<u8>> {
        let ssh = self.ssh.as_ref().context("Expected an SSH working tree")?;
        let args = std::iter::once(self.root().as_os_str())
            .chain(args.iter().copied())
            .collect::<Vec<_>>();
        // Keep the helper out of the command packet: macOS's mux socket can hit its buffer limit.
        ssh.worktree_output(
            self.root(),
            &args,
            r#"
[ "$PWD" = "$1" ] || { echo 'Remote working directory moved.' >&2; exit 1; }
shift
command -v python3 >/dev/null || { echo 'Remote GitUI Trash requires python3.' >&2; exit 1; }
exec python3 -I - "$@"
"#,
            Some(TRASH_COMMAND.as_bytes()),
        )
    }
}
