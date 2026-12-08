use std::{
    collections::HashMap,
    ffi::OsString,
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
};

use anyhow::{Context, Result, bail, ensure};

use super::{
    Area, Change, CommitSummary, Repository, file_pathspec, finish, git_command, git_path, text,
};

const COMMIT_SHOW: [&str; 5] =
    ["show", "--diff-merges=first-parent", "--format=", "--no-notes", "--no-show-signature"];

pub(super) const FIND_RENAMES: &str = "--find-renames=100%";

const DIFF_OPTIONS: [&str; 8] = [
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    FIND_RENAMES,
    "--unified=3",
    "--output-indicator-new=+",
    "--output-indicator-old=-",
    "--output-indicator-context= ",
];

const NUMSTAT_OPTIONS: [&str; 5] =
    ["--no-ext-diff", "--no-textconv", FIND_RENAMES, "--numstat", "-z"];

#[derive(Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: PathBuf,
    pub old_path: Option<PathBuf>,
    pub code: char,
    pub stats: Option<LineStats>,
}

impl ChangedFile {
    pub(super) fn paths(&self) -> impl Iterator<Item = &Path> {
        self.old_path.as_deref().into_iter().chain([self.path.as_path()])
    }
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

    pub(super) fn untracked_stats(&self, paths: &[&Path]) -> Result<HashMap<PathBuf, LineStats>> {
        if paths.is_empty() {
            return Ok(HashMap::new());
        }
        if let Some(ssh) = &self.ssh {
            let args = file_diff_args(Area::Untracked, &NUMSTAT_OPTIONS)?;
            let bytes = finish(ssh.git_each_path(self.root(), args, paths)?, false)?;
            return Ok(parse_numstat(&bytes));
        }
        Ok(paths
            .iter()
            .filter_map(|&path| {
                let bytes = self.file_diff(Area::Untracked, [path], &NUMSTAT_OPTIONS).ok()?;
                Some((path.to_owned(), parse_numstat(&bytes).remove(path)?))
            })
            .collect())
    }

    pub fn commit_diff(&self, commit: &CommitSummary, path: &Path) -> Result<String> {
        let old_path = commit
            .files
            .iter()
            .find(|file| file.path == path)
            .and_then(|file| file.old_path.as_deref());
        let paths =
            old_path.into_iter().chain([path]).map(file_pathspec).collect::<Result<Vec<_>>>()?;
        let args = ["--no-literal-pathspecs"]
            .into_iter()
            .chain(COMMIT_SHOW)
            .chain(DIFF_OPTIONS)
            .chain([commit.id(), "--"])
            .map(OsString::from)
            .chain(paths);
        Ok(text(&self.run(args)?))
    }

    pub(crate) fn staged_diff(&self, limit: u64) -> Result<Vec<u8>> {
        let mut git = git_command(self.local_root()?)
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
        let bytes = self.file_diff(change.area, change.file.paths(), &DIFF_OPTIONS)?;
        Ok(text(&bytes))
    }

    fn file_diff<'a>(
        &self,
        area: Area,
        paths: impl IntoIterator<Item = &'a Path>,
        options: &[&'a str],
    ) -> Result<Vec<u8>> {
        let untracked = area == Area::Untracked;
        let paths = paths
            .into_iter()
            .map(
                |path| {
                    if untracked { Ok(path.as_os_str().to_owned()) } else { file_pathspec(path) }
                },
            )
            .collect::<Result<Vec<_>>>()?;
        let args = file_diff_args(area, options)?.chain(paths);
        finish(self.output(args)?, untracked)
    }
}

fn file_diff_args<'a>(
    area: Area,
    options: &'a [&'a str],
) -> Result<impl Iterator<Item = OsString> + 'a> {
    let mode = match area {
        Area::Working => None,
        Area::Staged => Some("--cached"),
        Area::Untracked => Some("--no-index"),
        Area::Conflicted => bail!("Resolve this conflict outside GitUI, then refresh."),
    };
    Ok(["--no-literal-pathspecs", "--no-optional-locks", "diff"]
        .into_iter()
        .chain(mode)
        .chain(options.iter().copied())
        .chain(["--"])
        .chain((area == Area::Untracked).then_some("/dev/null"))
        .map(OsString::from))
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
        // Renames and no-index diffs put both paths after the empty path field.
        if path.is_empty() {
            let Some(new_path) = records.nth(1) else {
                break;
            };
            path = new_path;
        }
        if let (Some(additions), Some(deletions), Ok(path)) =
            (number(additions), number(deletions), git_path(path))
        {
            stats.insert(path, LineStats { additions, deletions });
        }
    }
    stats
}
