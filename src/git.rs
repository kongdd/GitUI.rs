use std::{
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::{Command, Output},
};

use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, FixedOffset};

mod index;
mod sync;
mod watch;
pub use sync::{SyncAction, SyncTargets};
pub use watch::{RefreshScope, Watch};

#[derive(Clone)]
pub struct Repository(PathBuf);

#[derive(PartialEq, Eq)]
pub struct Status {
    pub branch: String,
    pub changes: Vec<Change>,
}

#[derive(PartialEq, Eq)]
pub struct CommitSummary {
    id: String,
    pub tree_id: String,
    pub parents: Vec<String>,
    pub authored_at: DateTime<FixedOffset>,
    pub author: String,
    pub author_email: String,
    pub subject: String,
    pub files: Vec<ChangedFile>,
}

impl CommitSummary {
    pub fn id(&self) -> &str {
        &self.id
    }
}

#[derive(PartialEq, Eq)]
pub struct RefGroup {
    pub title: &'static str,
    pub refs: Vec<Reference>,
}

#[derive(PartialEq, Eq)]
pub struct Reference {
    pub name: String,
    target: String,
}

impl Reference {
    pub fn points_to(&self, commit: &CommitSummary) -> bool {
        self.target == commit.id
    }
}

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

const NUMSTAT_OPTIONS: [&str; 5] = [
    "--no-ext-diff",
    "--no-textconv",
    "--no-renames",
    "--numstat",
    "-z",
];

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChangeStats {
    pub files: usize,
    pub lines: Option<LineStats>,
}

impl ChangeStats {
    fn from_changes<'a>(changes: impl Iterator<Item = &'a Change> + Clone) -> Self {
        Self {
            files: changes.clone().count(),
            lines: LineStats::total(changes.map(|change| &change.file)),
        }
    }
}

pub struct ChangeGroup {
    pub area: Area,
    pub indices: Vec<usize>,
    pub lines: Option<LineStats>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PendingStats {
    pub total: ChangeStats,
    pub staged: ChangeStats,
    pub unstaged: ChangeStats,
}

impl PendingStats {
    pub fn title(&self) -> String {
        let staged = self.staged.files;
        let unstaged = self.unstaged.files;
        let label = |count, area| {
            let unit = if count == 1 { "file" } else { "files" };
            format!("{count} {area} {unit}")
        };
        match (staged, unstaged) {
            (0, 0) => "No changes".into(),
            (0, count) => label(count, "unstaged"),
            (count, 0) => label(count, "staged"),
            (staged, unstaged) => format!(
                "{}, {}",
                label(staged, "staged"),
                label(unstaged, "unstaged")
            ),
        }
    }
}

impl Status {
    pub fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }

    pub fn pending_stats(&self) -> PendingStats {
        let changes = self.changes.iter();
        PendingStats {
            total: ChangeStats {
                files: changes
                    .clone()
                    .map(|c| &c.file.path)
                    .collect::<HashSet<_>>()
                    .len(),
                lines: LineStats::total(changes.clone().map(|c| &c.file)),
            },
            staged: ChangeStats::from_changes(changes.clone().filter(|c| c.area == Area::Staged)),
            unstaged: ChangeStats::from_changes(changes.filter(|c| c.area != Area::Staged)),
        }
    }

    pub fn groups(&self) -> impl Iterator<Item = ChangeGroup> {
        Area::ALL.into_iter().filter_map(|area| {
            let indices: Vec<_> = self
                .changes
                .iter()
                .enumerate()
                .filter_map(|(index, change)| (change.area == area).then_some(index))
                .collect();
            if indices.is_empty() {
                return None;
            }
            let lines = LineStats::total(indices.iter().map(|&index| &self.changes[index].file));
            Some(ChangeGroup {
                area,
                indices,
                lines,
            })
        })
    }

    /// For each current change, find its previous row by area and path, not by stats.
    pub fn previous_rows(&self, previous: &Self) -> Vec<Option<usize>> {
        let rows: HashMap<_, _> = previous
            .changes
            .iter()
            .enumerate()
            .map(|(index, change)| ((change.area, change.file.path.as_path()), index))
            .collect();
        self.changes
            .iter()
            .map(|change| {
                rows.get(&(change.area, change.file.path.as_path()))
                    .copied()
            })
            .collect()
    }

    pub fn commit_state(&self) -> CommitState {
        let mut staged = 0;
        for change in &self.changes {
            match change.area {
                Area::Conflicted => return CommitState::Conflicted,
                Area::Staged => staged += 1,
                _ => {}
            }
        }
        match staged {
            0 => CommitState::Empty,
            count => CommitState::Ready(count),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Area {
    Working,
    Untracked,
    Staged,
    Conflicted,
}

impl Area {
    pub const ALL: [Self; 4] = [
        Self::Conflicted,
        Self::Working,
        Self::Untracked,
        Self::Staged,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Working => "Working Directory",
            Self::Untracked => "Untracked Files",
            Self::Staged => "Staged Files",
            Self::Conflicted => "Conflicts",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Change {
    pub file: ChangedFile,
    pub area: Area,
}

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
        files
            .into_iter()
            .filter_map(|file| file.stats)
            .reduce(|a, b| Self {
                additions: a.additions + b.additions,
                deletions: a.deletions + b.deletions,
            })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IndexAction {
    Stage,
    Unstage,
}

impl Area {
    pub fn index_action(self) -> Option<IndexAction> {
        match self {
            Self::Working | Self::Untracked => Some(IndexAction::Stage),
            Self::Staged => Some(IndexAction::Unstage),
            Self::Conflicted => None,
        }
    }

    pub fn can_discard(self) -> bool {
        self == Self::Working
    }
}

impl Change {
    pub fn action(&self) -> Option<IndexAction> {
        self.area.index_action()
    }
}

impl Repository {
    pub fn open(directory: &Path) -> Result<Self> {
        let bytes = finish(command(directory, ["rev-parse", "--show-toplevel"])?, false)?;
        let path = OsString::from_vec(bytes.strip_suffix(b"\n").unwrap_or(&bytes).to_vec());
        Ok(Self(PathBuf::from(path)))
    }

    pub fn root(&self) -> &Path {
        &self.0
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

    pub fn status(&self) -> Result<Status> {
        let branch = text(&self.run(["branch", "--show-current"])?)
            .trim_end()
            .to_owned();
        let mut changes = self.changes()?;
        for (area, mode) in [(Area::Working, None), (Area::Staged, Some("--cached"))] {
            if changes.iter().any(|change| change.area == area) {
                let stats = self.numstat(["diff"].into_iter().chain(mode))?;
                for change in changes.iter_mut().filter(|change| change.area == area) {
                    change.file.stats = stats.get(&change.file.path).copied();
                }
            }
        }
        for change in changes
            .iter_mut()
            .filter(|change| change.area == Area::Untracked)
        {
            change.file.stats = self.untracked_stats(&change.file.path);
        }
        Ok(Status {
            branch: if branch.is_empty() {
                "Detached HEAD".into()
            } else {
                branch
            },
            changes,
        })
    }

    fn changes(&self) -> Result<Vec<Change>> {
        let bytes = self.run([
            "--no-optional-locks",
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--untracked-files=all",
        ])?;
        Ok(parse_status(&bytes))
    }

    pub fn recent_commits(&self) -> Result<Vec<CommitSummary>> {
        if !self.has_head()? {
            return Ok(Vec::new());
        }
        self.log_commits(["HEAD"])
    }

    pub fn branch_history(&self) -> Result<(Vec<CommitSummary>, Option<String>)> {
        let head = self.head_id()?;
        let revisions = ["--branches", "--remotes"]
            .into_iter()
            .chain(head.as_deref());
        Ok((self.log_commits(revisions)?, head))
    }

    fn log_commits<'a>(
        &self,
        revisions: impl IntoIterator<Item = &'a str>,
    ) -> Result<Vec<CommitSummary>> {
        let args = [
            "log",
            "-80",
            "--topo-order",
            "-z",
            "--root",
            "--no-color",
            "--no-notes",
            "--no-show-signature",
            "--name-status",
            "--no-renames",
            "--diff-merges=first-parent",
            "--format=%x00%H%x00%T%x00%P%x00%aI%x00%an%x00%ae%x00%s",
        ];
        parse_history(&self.run(args.into_iter().chain(revisions).chain(["--"]))?)
    }

    pub fn locations(&self) -> Result<Vec<RefGroup>> {
        let refs = text(&self.run([
            "for-each-ref",
            "--format=%(refname)%09%(objectname)%09%(*objectname)%09%(symref)",
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ])?);
        Ok([
            ("Branches", "refs/heads/"),
            ("Remotes", "refs/remotes/"),
            ("Tags", "refs/tags/"),
        ]
        .into_iter()
        .map(|(title, prefix)| RefGroup {
            title,
            refs: refs
                .lines()
                .filter_map(|line| {
                    let mut fields = line.strip_prefix(prefix)?.split('\t');
                    let name = fields.next()?.to_owned();
                    let id = fields.next()?;
                    let peeled = fields.next()?;
                    fields.next()?.is_empty().then(|| Reference {
                        name,
                        target: if peeled.is_empty() { id } else { peeled }.to_owned(),
                    })
                })
                .collect(),
        })
        .collect())
    }

    pub fn commit_files(&self, commit: &CommitSummary) -> Result<Vec<ChangedFile>> {
        let stats = self.numstat([
            "show",
            "--diff-merges=first-parent",
            "--format=",
            "--no-notes",
            "--no-show-signature",
            &commit.id,
        ])?;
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

    fn numstat<'a>(
        &self,
        args: impl IntoIterator<Item = &'a str>,
    ) -> Result<HashMap<PathBuf, LineStats>> {
        let bytes = self.run(
            ["--no-optional-locks"]
                .into_iter()
                .chain(args)
                .chain(NUMSTAT_OPTIONS)
                .chain(["--"]),
        )?;
        Ok(parse_numstat(&bytes))
    }

    fn untracked_stats(&self, path: &Path) -> Option<LineStats> {
        let bytes = self
            .file_diff(Area::Untracked, path, &NUMSTAT_OPTIONS)
            .ok()?;
        parse_numstat(&bytes).remove(path)
    }

    pub fn commit_diff(&self, commit: &CommitSummary, path: &Path) -> Result<String> {
        let args = [
            "show",
            "--diff-merges=first-parent",
            "--format=",
            "--no-notes",
            "--no-show-signature",
        ]
        .into_iter()
        .chain(DIFF_OPTIONS)
        .chain([&commit.id, "--"])
        .map(OsStr::new)
        .chain([path.as_os_str()]);
        Ok(text(&self.run(args)?))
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
        self.run(args)?;
        Ok(())
    }

    fn has_head(&self) -> Result<bool> {
        Ok(self.head_id()?.is_some())
    }

    fn head_id(&self) -> Result<Option<String>> {
        let output = command(self.root(), ["rev-parse", "--verify", "--quiet", "HEAD"])?;
        if output.status.code() == Some(1) {
            return Ok(None);
        }
        Ok(Some(text(&finish(output, false)?).trim_end().to_owned()))
    }

    fn run(&self, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Result<Vec<u8>> {
        finish(command(self.root(), args)?, false)
    }
}

fn parse_status(bytes: &[u8]) -> Vec<Change> {
    let mut changes = Vec::new();
    for entry in bytes.split(|&byte| byte == 0) {
        let [index, work, b' ', path @ ..] = entry else {
            continue;
        };
        let mut add = |area, code| {
            changes.push(Change {
                file: ChangedFile {
                    path: git_path(path),
                    code,
                    stats: None,
                },
                area,
            })
        };
        match (*index, *work) {
            (b'?', b'?') => add(Area::Untracked, '?'),
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => add(Area::Conflicted, '!'),
            (index, work) => {
                if work != b' ' {
                    add(Area::Working, char::from(work));
                }
                if index != b' ' {
                    add(Area::Staged, char::from(index));
                }
            }
        }
    }
    changes
}

fn parse_history(bytes: &[u8]) -> Result<Vec<CommitSummary>> {
    let mut fields = bytes.split(|&byte| byte == 0);
    ensure!(fields.next() == Some(&[]), "Invalid Git log header");
    let mut commits = Vec::new();
    while let Some(id) = fields.next().filter(|field| !field.is_empty()) {
        let [
            Some(tree_id),
            Some(parents),
            Some(date),
            Some(author),
            Some(author_email),
            Some(subject),
        ] = std::array::from_fn(|_| fields.next())
        else {
            bail!("Incomplete Git commit record");
        };
        let mut files = Vec::new();
        // The empty field after name-status records is the next commit marker.
        while let Some(status) = fields.next().filter(|field| !field.is_empty()) {
            let path = fields.next().context("Missing changed path")?;
            let [code] = status.strip_prefix(b"\n").unwrap_or(status) else {
                bail!("Invalid changed-file status");
            };
            files.push(ChangedFile {
                path: git_path(path),
                code: char::from(*code),
                stats: None,
            });
        }
        commits.push(CommitSummary {
            id: text(id),
            tree_id: text(tree_id),
            parents: text(parents)
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            authored_at: DateTime::parse_from_rfc3339(&text(date))
                .context("Invalid Git author date")?,
            author: text(author),
            author_email: text(author_email),
            subject: text(subject),
            files,
        });
    }
    Ok(commits)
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
            stats.insert(
                git_path(path),
                LineStats {
                    additions,
                    deletions,
                },
            );
        }
    }
    stats
}

fn git_path(bytes: &[u8]) -> PathBuf {
    PathBuf::from(OsStr::from_bytes(bytes))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn command(directory: &Path, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Result<Output> {
    git_command(directory)
        .args(args)
        .output()
        .context("Could not run Git")
}

fn git_command(directory: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(directory)
        .args(["--no-pager", "--literal-pathspecs"])
        .env("GIT_TERMINAL_PROMPT", "0");
    command
}

fn finish(output: Output, allow_diff: bool) -> Result<Vec<u8>> {
    if output.status.success() || (allow_diff && output.status.code() == Some(1)) {
        return Ok(output.stdout);
    }
    let detail = text(&output.stderr);
    ensure!(
        !detail.trim().is_empty(),
        "Git exited with {}",
        output.status
    );
    bail!("{}", detail.trim())
}
