use std::{
    collections::HashMap,
    ffi::OsString,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    process::Stdio,
    thread,
};

use anyhow::{Context, Result, bail, ensure};

use crate::patch::Patch;

use super::{
    Area, Change, CommitSummary, Repository, file_pathspec, finish, git_command, git_path,
    history::read::read_changed_file, text,
};

#[cfg(test)]
#[path = "../../tests/git/diff.rs"]
mod tests;

const COMMIT_SHOW: [&str; 5] =
    ["show", "--diff-merges=first-parent", "--format=", "--no-notes", "--no-show-signature"];

pub(super) const FIND_RENAMES: &str = "--find-renames";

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

const WORKING_DIFF_OPTIONS: &[&str] = &["--src-prefix=a/", "--dst-prefix=b/", "--submodule=short"];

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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HunkAction {
    Discard,
    Stage,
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
        Ok(with_stats(commit.files.clone(), stats))
    }

    pub fn compare_files(
        &self,
        base: &CommitSummary,
        head: &CommitSummary,
    ) -> Result<Vec<ChangedFile>> {
        // One Git invocation (and one SSH round trip): raw records precede numstat.
        let args = ["--no-optional-locks", "diff", "--raw"]
            .into_iter()
            .chain(NUMSTAT_OPTIONS)
            .chain([base.id(), head.id(), "--"]);
        let bytes = self.run(args)?;
        let mut fields = bytes.split(|&byte| byte == 0).peekable();
        let mut files = Vec::new();
        while let Some(raw) = fields.next_if(|field| field.starts_with(b":")) {
            let status = raw.rsplit(|&byte| byte == b' ').next().unwrap();
            files.push(read_changed_file(status, &mut fields)?);
        }
        Ok(with_stats(files, numstat_records(fields)))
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
        let collect = |paths: &[&Path]| -> HashMap<_, _> {
            paths
                .iter()
                .filter_map(|&path| {
                    let bytes = self.file_diff(Area::Untracked, [path], &NUMSTAT_OPTIONS).ok()?;
                    Some((path.to_owned(), parse_numstat(&bytes).remove(path)?))
                })
                .collect()
        };
        const WORKERS: usize = 4;
        if paths.len() < WORKERS {
            return Ok(collect(paths));
        }
        // Git's no-index diff accepts one file at a time; overlap those reads without flooding the mount.
        Ok(thread::scope(|scope| {
            let workers: Vec<_> = paths
                .chunks(paths.len().div_ceil(WORKERS))
                .map(|chunk| scope.spawn(|| collect(chunk)))
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().expect("untracked stats worker panicked"))
                .collect()
        }))
    }

    pub fn commit_diff(&self, commit: &CommitSummary, path: &Path) -> Result<String> {
        Ok(text(&self.commit_file_diff(commit, path, &DIFF_OPTIONS)?))
    }

    pub fn commit_patch(&self, commit: &CommitSummary, path: &Path) -> Result<Patch> {
        self.commit_preview_patch(commit, path, false)
    }

    pub fn commit_preview_patch(
        &self,
        commit: &CommitSummary,
        path: &Path,
        image: bool,
    ) -> Result<Patch> {
        preview_patch(path, image, |options| self.commit_file_diff(commit, path, options))
    }

    fn commit_file_diff(
        &self,
        commit: &CommitSummary,
        path: &Path,
        options: &[&str],
    ) -> Result<Vec<u8>> {
        let old_path = commit
            .files
            .iter()
            .find(|file| file.path == path)
            .and_then(|file| file.old_path.as_deref());
        self.revision_diff(None, commit, old_path.into_iter().chain([path]), options)
    }

    pub fn revision_preview_patch(
        &self,
        base: Option<&CommitSummary>,
        head: &CommitSummary,
        file: &ChangedFile,
        image: bool,
    ) -> Result<Patch> {
        preview_patch(&file.path, image, |options| {
            self.revision_diff(base, head, file.paths(), options)
        })
    }

    fn revision_diff<'a>(
        &self,
        base: Option<&CommitSummary>,
        head: &CommitSummary,
        paths: impl Iterator<Item = &'a Path>,
        options: &[&str],
    ) -> Result<Vec<u8>> {
        let command: &[&str] = if base.is_some() { &["diff"] } else { &COMMIT_SHOW };
        let paths = paths.map(file_pathspec).collect::<Result<Vec<_>>>()?;
        let args = ["--no-literal-pathspecs"]
            .into_iter()
            .chain(command.iter().copied())
            .chain(options.iter().copied())
            .chain(base.map(CommitSummary::id))
            .chain([head.id(), "--"])
            .map(OsString::from)
            .chain(paths);
        self.run(args)
    }

    pub(crate) fn staged_diff(&self, limit: u64) -> Result<Vec<u8>> {
        let args = ["--no-optional-locks", "diff", "--cached", "--submodule=short"]
            .into_iter()
            .chain(DIFF_OPTIONS)
            .chain(["--"]);
        if let Some(ssh) = &self.ssh {
            let diff = ssh.git_limited(self.root(), args, limit.saturating_add(1))?;
            ensure!(
                diff.len() as u64 <= limit,
                "Staged diff exceeds {limit} bytes. Stage fewer changes and retry."
            );
            return Ok(diff);
        }
        let mut git = git_command(self.root())
            .args(args)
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
        Ok(text(&self.diff_bytes(change)?))
    }

    pub fn diff_bytes(&self, change: &Change) -> Result<Vec<u8>> {
        self.file_diff(change.area, change.file.paths(), &DIFF_OPTIONS)
    }

    pub fn change_patch(&self, change: &Change, image: bool) -> Result<Patch> {
        preview_patch(&change.file.path, image, |options| {
            self.file_diff(change.area, change.file.paths(), options)
        })
    }

    pub fn can_edit_hunks(&self, change: &Change, diff: &str) -> bool {
        hunk_preamble(change, diff).is_some()
    }

    pub fn is_only_hunk_change(&self, change: &Change, diff: &str) -> bool {
        hunk_preamble(change, diff).is_some_and(|preamble| {
            !preamble
                .lines()
                .any(|line| line.starts_with("old mode ") || line.starts_with("new mode "))
                && !diff[preamble.len()..].contains("\n@@ ")
        })
    }

    pub fn edit_hunk(
        &self,
        change: &Change,
        expected: &str,
        header: &str,
        action: HunkAction,
    ) -> Result<()> {
        let preamble =
            hunk_preamble(change, expected).context("Not an editable working-tree diff")?;
        let hunk = find_hunk(expected, header).context("Hunk not found")?;
        let current = self.diff_bytes(change)?;
        ensure!(current == expected.as_bytes(), "Diff changed. Refresh and try again.");
        ensure!(!expected.contains("\ndiff --git "), "Select a single-file diff");

        let mut patch = tempfile::tempfile()?;
        // Keep file creation/deletion metadata, but never apply a separate mode change.
        for line in preamble.split_inclusive('\n') {
            if !["old mode ", "new mode ", "index "].iter().any(|prefix| line.starts_with(prefix)) {
                patch.write_all(line.as_bytes())?;
            }
        }
        patch.write_all(hunk.as_bytes())?;
        patch.rewind()?;
        let mode = match action {
            HunkAction::Discard => "--reverse",
            HunkAction::Stage => "--cached",
        };
        let args = ["-c", "apply.ignoreWhitespace=no", "apply", "--whitespace=nowarn", mode, "-"];
        let output = self.output_with(args, Some(patch), &[])?;
        finish(output, false)?;
        Ok(())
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

fn preview_patch(
    path: &Path,
    image: bool,
    diff: impl Fn(&[&str]) -> Result<Vec<u8>>,
) -> Result<Patch> {
    let bytes = diff(&DIFF_OPTIONS)?;
    if image {
        return Ok(Patch::for_image(path, bytes));
    }
    let patch = Patch::from_bytes(path, bytes);
    if !patch.has_binary_notice() {
        return Ok(patch);
    }
    // Read the sizes and patch together: the working file may have changed since the first diff.
    let options = [&DIFF_OPTIONS[..], &["--patch-with-stat"]].concat();
    Ok(Patch::from_diffstat(path, diff(&options)?))
}

fn hunk_preamble<'a>(change: &Change, diff: &'a str) -> Option<&'a str> {
    if change.area != Area::Working
        || !matches!(change.file.code, 'M' | 'D')
        || change.file.old_path.is_some()
    {
        return None;
    }
    let (preamble, _) = diff.split_once("\n@@ ")?;
    let mut modes = preamble.lines().filter_map(|line| {
        if let Some(index) = line.strip_prefix("index ") {
            return index.split_once(' ').map(|(_, mode)| mode);
        }
        ["old mode ", "new mode ", "deleted file mode "]
            .into_iter()
            .find_map(|prefix| line.strip_prefix(prefix))
    });
    let regular = |mode| matches!(mode, "100644" | "100755");
    (modes.next().is_some_and(regular) && modes.all(regular)).then(|| &diff[..preamble.len() + 1])
}

fn find_hunk<'a>(diff: &'a str, header: &str) -> Option<&'a str> {
    let mut starts = diff.match_indices("\n@@ ").map(|(offset, _)| offset + 1);
    let start = starts.by_ref().find(|&start| diff[start..].lines().next() == Some(header))?;
    Some(&diff[start..starts.next().unwrap_or(diff.len())])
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
    let working_options = if area == Area::Working { WORKING_DIFF_OPTIONS } else { &[] };
    Ok(["--no-literal-pathspecs", "--no-optional-locks", "diff"]
        .into_iter()
        .chain(mode)
        .chain(working_options.iter().copied())
        .chain(options.iter().copied())
        .chain(["--"])
        .chain((area == Area::Untracked).then_some("/dev/null"))
        .map(OsString::from))
}

fn with_stats(mut files: Vec<ChangedFile>, stats: HashMap<PathBuf, LineStats>) -> Vec<ChangedFile> {
    for file in &mut files {
        file.stats = stats.get(&file.path).copied();
    }
    files
}

fn parse_numstat(bytes: &[u8]) -> HashMap<PathBuf, LineStats> {
    numstat_records(bytes.split(|&byte| byte == 0))
}

fn numstat_records<'a>(mut records: impl Iterator<Item = &'a [u8]>) -> HashMap<PathBuf, LineStats> {
    let number = |bytes| std::str::from_utf8(bytes).ok()?.parse().ok();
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
