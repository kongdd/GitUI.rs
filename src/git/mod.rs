use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Output},
};

use anyhow::{Context, Result, bail, ensure};

mod change_ops;
mod contents;
mod diff;
mod discard;
pub mod github;
pub mod history;
mod linked_worktrees;
pub mod ssh;
mod status;
mod sync;
mod watch;
mod worktree_files;

pub use contents::ChangeSide;
pub use diff::{ChangedFile, HunkAction, LineStats};
pub use discard::RemovalPlan;
pub use history::read::{CommitSummary, RefGroup, Reference};
pub use linked_worktrees::{
    AddedWorktree, PrunePlan, WorktreeAction, WorktreeArchive, WorktreeCheckout, WorktreeEntry,
    WorktreeList,
};
pub use status::{
    Area, Change, ChangeGroup, ChangeStats, IndexAction, PendingStats, RemovalAction, Status,
};
pub use sync::{SyncAction, SyncTargets};
pub use watch::{RefreshScope, Watch};
pub use worktree_files::RemoteTrashEntry;

#[derive(Clone)]
pub struct Repository {
    root: PathBuf,
    ssh: Option<ssh::Connection>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitState {
    Empty,
    Ready(usize),
    Conflicted,
}

#[derive(Clone, Copy)]
pub enum CommitMode {
    Normal,
    Amend,
    NoVerify,
    AmendNoVerify,
}

impl CommitMode {
    pub fn allows(self, state: CommitState, has_head: bool, message: &str) -> bool {
        let staged = matches!(state, CommitState::Ready(_));
        let has_message = !message.trim().is_empty();
        if self.is_amend() {
            has_head && state != CommitState::Conflicted && (staged || has_message)
        } else {
            staged && has_message
        }
    }

    fn is_amend(self) -> bool {
        matches!(self, Self::Amend | Self::AmendNoVerify)
    }
}

impl Repository {
    pub fn open(directory: &Path) -> Result<Self> {
        let bytes = finish(command(directory, ["rev-parse", "--show-toplevel"])?, false)?;
        let root = git_output_path(&bytes)?;
        #[cfg(windows)]
        let root = root.canonicalize()?;
        Ok(Self { root, ssh: None })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn is_local(&self) -> bool {
        self.ssh.is_none()
    }

    pub(crate) fn ssh_host(&self) -> Option<&ssh::Host> {
        self.ssh.as_ref().map(|ssh| &ssh.host)
    }

    pub fn ssh_label(&self) -> Option<String> {
        self.ssh.as_ref().map(|ssh| ssh.label(&self.root))
    }

    pub fn same_location(&self, other: &Self) -> bool {
        self.root == other.root
            && match (&self.ssh, &other.ssh) {
                (None, None) => true,
                (Some(a), Some(b)) => a.same_host(b),
                _ => false,
            }
    }

    fn local_root(&self) -> Result<&Path> {
        ensure!(self.is_local(), "This operation requires a local working tree.");
        Ok(self.root())
    }

    pub fn author_identity(&self) -> Result<String> {
        let identity = text(&self.run(["var", "GIT_AUTHOR_IDENT"])?);
        // Git appends the timestamp and timezone to "Name <email>".
        let author = identity
            .trim_end()
            .rsplitn(3, ' ')
            .nth(2)
            .filter(|author| author.ends_with('>'))
            .context("Invalid Git author identity")?;
        Ok(author.to_owned())
    }

    fn current_branch(&self) -> Result<Option<String>> {
        let branch = text(&self.run(["branch", "--show-current"])?);
        let branch = branch.trim_end();
        Ok((!branch.is_empty()).then(|| branch.to_owned()))
    }

    pub fn commit(&self, message: &str) -> Result<()> {
        self.commit_with_mode(CommitMode::Normal, message)
    }

    pub fn commit_with_mode(&self, mode: CommitMode, message: &str) -> Result<()> {
        let amend = mode.is_amend();
        let empty = message.trim().is_empty();
        ensure!(amend || !empty, "Enter a commit message.");
        let mut args = vec!["commit"];
        if amend {
            args.push("--amend");
        }
        if matches!(mode, CommitMode::NoVerify | CommitMode::AmendNoVerify) {
            args.push("--no-verify");
        }
        if empty {
            args.push("--no-edit");
        } else {
            args.extend(["-m", message]);
        }
        self.run_commit(&args)
    }

    fn run_commit(&self, args: &[&str]) -> Result<()> {
        let output = match &self.ssh {
            Some(ssh) => ssh.git_commit(&self.root, args)?,
            None => self.output(args)?,
        };
        finish(output, false).map(|_| ()).map_err(commit_error)
    }

    fn has_head(&self) -> Result<bool> {
        Ok(self.head_id()?.is_some())
    }

    pub fn head_id(&self) -> Result<Option<String>> {
        let output = self.output(["rev-parse", "--verify", "--quiet", "HEAD"])?;
        if output.status.code() == Some(1) {
            return Ok(None);
        }
        Ok(Some(text(&finish(output, false)?).trim_end().to_owned()))
    }

    fn run(&self, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Result<Vec<u8>> {
        finish(self.output(args)?, false)
    }

    fn output(&self, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Result<Output> {
        self.output_with(args, None, &[])
    }

    fn output_with(
        &self,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
        input: Option<File>,
        env: &[(&str, &OsStr)],
    ) -> Result<Output> {
        if let Some(ssh) = &self.ssh {
            return ssh.git_with(&self.root, args, input, env);
        }
        let mut command = git_command(&self.root);
        command.args(args).envs(env.iter().copied());
        if let Some(input) = input {
            command.stdin(input);
        }
        command.output().context("Could not run Git")
    }
}

fn stdin_file(contents: &[u8]) -> Result<File> {
    let mut file = tempfile::tempfile()?;
    file.write_all(contents)?;
    file.rewind()?;
    Ok(file)
}

fn git_os_str(bytes: &[u8]) -> Result<&OsStr> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        Ok(OsStr::from_bytes(bytes))
    }
    #[cfg(windows)]
    {
        Ok(OsStr::new(std::str::from_utf8(bytes).context("Git returned invalid UTF-8")?))
    }
}

fn git_path(bytes: &[u8]) -> Result<PathBuf> {
    Ok(PathBuf::from(git_os_str(bytes)?))
}

fn git_output_path(bytes: &[u8]) -> Result<PathBuf> {
    // Git terminates paths with LF, even on Windows. Do not trim the path itself.
    git_path(bytes.strip_suffix(b"\n").unwrap_or(bytes))
}

fn file_pathspec(path: &Path) -> Result<OsString> {
    // Literal pathspecs also select descendants; an escaped glob matches only this file.
    let mut spec = b":(top,glob)".to_vec();
    for (index, byte) in path.as_os_str().as_encoded_bytes().iter().copied().enumerate() {
        if index == 0 || matches!(byte, b'\\' | b'*' | b'?' | b'[') {
            spec.push(b'\\');
        }
        spec.push(byte);
    }
    Ok(git_os_str(&spec)?.to_owned())
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn command(directory: &Path, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Result<Output> {
    git_command(directory).args(args).output().context("Could not run Git")
}

const GIT_OPTIONS: [&str; 2] = ["--no-pager", "--literal-pathspecs"];

fn git_command(directory: &Path) -> Command {
    let mut command = crate::process::command("git");
    command.current_dir(directory).args(GIT_OPTIONS).env("GIT_TERMINAL_PROMPT", "0");
    command
}

fn commit_error(error: anyhow::Error) -> anyhow::Error {
    let detail = plain_terminal_text(&error.to_string());
    let rustfmt_diff = detail.lines().any(|line| {
        line.strip_prefix("Diff in ")
            .and_then(|line| line.strip_suffix(':'))
            .and_then(|line| line.rsplit_once(':'))
            .is_some_and(|(path, line)| path.ends_with(".rs") && line.parse::<u32>().is_ok())
    });
    if rustfmt_diff {
        anyhow::anyhow!(
            "Rust formatting check failed. Run cargo fmt, stage the formatting changes, and retry the commit.\n\n{detail}"
        )
    } else {
        anyhow::anyhow!(detail)
    }
}

fn plain_terminal_text(text: &str) -> String {
    let mut chars = text.chars().peekable();
    let mut plain = String::with_capacity(text.len());
    while let Some(ch) = chars.next() {
        if ch != '\x1b' {
            plain.push(ch);
            continue;
        }
        let (body, end) = if chars.next_if_eq(&'[').is_some() {
            (' '..='?', '@'..='~') // CSI, e.g. SGR colors
        } else {
            (' '..='/', '0'..='~') // ESC sequence, e.g. (B charset reset
        };
        while chars.next_if(|ch| body.contains(ch)).is_some() {}
        chars.next_if(|ch| end.contains(ch));
    }
    plain
}

fn finish(output: Output, allow_diff: bool) -> Result<Vec<u8>> {
    if output.status.success() || (allow_diff && output.status.code() == Some(1)) {
        return Ok(output.stdout);
    }
    let detail = text(&output.stderr);
    ensure!(!detail.trim().is_empty(), "Git exited with {}", output.status);
    bail!("{}", detail.trim())
}
