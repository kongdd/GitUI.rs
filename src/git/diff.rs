use std::{
    collections::HashMap,
    ffi::OsStr,
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
};

use anyhow::{Context, Result, bail, ensure};

use super::{
    Area, Change, CommitSummary, Repository, command, finish, git_command, git_path, text,
};

const COMMIT_SHOW: [&str; 5] =
    ["show", "--diff-merges=first-parent", "--format=", "--no-notes", "--no-show-signature"];

const DIFF_OPTIONS: [&str; 8] = [
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--no-renames",
    "--unified=3",
    "--output-indicator-new=+",
    "--output-indicator-old=-",
    "--output-indicator-context= ",
];

const NUMSTAT_OPTIONS: [&str; 5] =
    ["--no-ext-diff", "--no-textconv", "--no-renames", "--numstat", "-z"];

#[derive(Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: PathBuf,
    pub code: char,
    pub stats: Option<LineStats>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineStats {
    pub additions: usize,
    pub deletions: usize,
}

impl LineStats {
    pub fn total<'a>(files: impl IntoIterator<Item = &'a ChangedFile>) -> Option<Self> {
        files.into_iter().filter_map(|file| file.stats).reduce(|a, b| Self {
            additions: a.additions + b.additions,
            deletions: a.deletions + b.deletions,
        })
    }
}

impl Repository {
    pub fn commit_files(&self, commit: &CommitSummary) -> Result<Vec<ChangedFile>> {
        let stats = self.numstat(COMMIT_SHOW.into_iter().chain([commit.id()]))?;
        Ok(commit
            .files
            .iter()
            .cloned()
            .map(|mut file| {
                file.stats = stats.get(&file.path).copied();
                file
            })
            .collect())
    }

    pub(super) fn numstat<'a>(
        &self,
        args: impl IntoIterator<Item = &'a str>,
    ) -> Result<HashMap<PathBuf, LineStats>> {
        let bytes = self.run(
            ["--no-optional-locks"].into_iter().chain(args).chain(NUMSTAT_OPTIONS).chain(["--"]),
        )?;
        Ok(parse_numstat(&bytes))
    }

    pub(super) fn untracked_stats(&self, path: &Path) -> Option<LineStats> {
        let bytes = self.file_diff(Area::Untracked, path, &NUMSTAT_OPTIONS).ok()?;
        parse_numstat(&bytes).remove(path)
    }

    pub fn commit_diff(&self, commit: &CommitSummary, path: &Path) -> Result<String> {
        let args = COMMIT_SHOW
            .into_iter()
            .chain(DIFF_OPTIONS)
            .chain([commit.id(), "--"])
            .map(OsStr::new)
            .chain([path.as_os_str()]);
        Ok(text(&self.run(args)?))
    }

    pub(crate) fn staged_diff(&self, limit: u64) -> Result<Vec<u8>> {
        let mut git = git_command(self.root())
            .args(["--no-optional-locks", "diff", "--cached", "--submodule=short"])
            .args(DIFF_OPTIONS)
            .arg("--")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("Could not run Git")?;
        let mut diff = Vec::new();
        let read = git.stdout.take().unwrap().take(limit + 1).read_to_end(&mut diff);
        let oversized = diff.len() as u64 > limit;
        if read.is_err() || oversized {
            let _ = git.kill();
        }
        let status = git.wait()?;
        read?;
        ensure!(!oversized, "Staged diff exceeds {limit} bytes. Stage fewer changes and retry.");
        ensure!(status.success(), "Could not read staged changes: {status}");
        Ok(diff)
    }

    pub fn diff(&self, change: &Change) -> Result<String> {
        let bytes = self.file_diff(change.area, &change.file.path, &DIFF_OPTIONS)?;
        Ok(text(&bytes))
    }

    fn file_diff(&self, area: Area, path: &Path, options: &[&str]) -> Result<Vec<u8>> {
        let mode = match area {
            Area::Working => None,
            Area::Staged => Some("--cached"),
            Area::Untracked => Some("--no-index"),
            Area::Conflicted => bail!("Resolve this conflict outside GitUI, then refresh."),
        };
        let untracked = area == Area::Untracked;
        let args = ["--no-optional-locks", "diff"]
            .into_iter()
            .chain(mode)
            .chain(options.iter().copied())
            .chain(["--"])
            .map(OsStr::new)
            .chain(untracked.then_some(OsStr::new("/dev/null")))
            .chain([path.as_os_str()]);
        finish(command(self.root(), args)?, untracked)
    }
}

fn parse_numstat(bytes: &[u8]) -> HashMap<PathBuf, LineStats> {
    let number = |bytes| std::str::from_utf8(bytes).ok()?.parse().ok();
    let mut records = bytes.split(|&byte| byte == 0);
    let mut stats = HashMap::new();
    while let Some(record) = records.next() {
        let mut fields = record.splitn(3, |&byte| byte == b'\t');
        let (Some(additions), Some(deletions), Some(mut path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        // A no-index diff emits an empty path followed by the old and new paths.
        if path.is_empty() {
            let Some(new_path) = records.nth(1) else {
                break;
            };
            path = new_path;
        }
        if let (Some(additions), Some(deletions)) = (number(additions), number(deletions)) {
            stats.insert(git_path(path), LineStats { additions, deletions });
        }
    }
    stats
}
