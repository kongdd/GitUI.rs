use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::{Command, Output},
};

use anyhow::{Context, Result, bail, ensure};

mod sync;
pub use sync::{SyncAction, SyncTargets};

#[derive(Clone)]
pub struct Repository(PathBuf);

pub struct Status {
    pub branch: String,
    pub changes: Vec<Change>,
}

pub struct CommitSummary {
    id: String,
    pub tree_id: String,
    pub parents: Vec<String>,
    pub date: String,
    pub time: String,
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

pub struct RefGroup {
    pub title: &'static str,
    pub refs: Vec<Reference>,
}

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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CommitState {
    Empty,
    Ready,
    Conflicted,
}

impl Status {
    pub fn commit_state(&self) -> CommitState {
        if self
            .changes
            .iter()
            .any(|file| file.area == Area::Conflicted)
        {
            CommitState::Conflicted
        } else if self.changes.iter().any(|file| file.area == Area::Staged) {
            CommitState::Ready
        } else {
            CommitState::Empty
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineStats {
    pub additions: usize,
    pub deletions: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IndexAction {
    Stage,
    Unstage,
}

impl Change {
    pub fn action(&self) -> Option<IndexAction> {
        match self.area {
            Area::Working | Area::Untracked => Some(IndexAction::Stage),
            Area::Staged => Some(IndexAction::Unstage),
            Area::Conflicted => None,
        }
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
        let changes = self.run([
            "--no-optional-locks",
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--untracked-files=all",
        ])?;
        let mut changes = parse_status(&changes);
        for (area, mode) in [(Area::Working, None), (Area::Staged, Some("--cached"))] {
            if changes.iter().any(|change| change.area == area) {
                let stats = self.numstat(["diff"].into_iter().chain(mode))?;
                for change in changes.iter_mut().filter(|change| change.area == area) {
                    change.file.stats = stats.get(&change.file.path).copied();
                }
            }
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

    pub fn recent_commits(&self) -> Result<Vec<CommitSummary>> {
        if !self.has_head()? {
            return Ok(Vec::new());
        }
        let log = self.run([
            "log",
            "-80",
            "-z",
            "--root",
            "--no-color",
            "--no-notes",
            "--no-show-signature",
            "--name-status",
            "--no-renames",
            "--diff-merges=first-parent",
            "--date=format-local:%b %e, %H:%M",
            "--format=%x00%H%x00%T%x00%P%x00%aI%x00%ad%x00%an%x00%ae%x00%s",
            "HEAD",
            "--",
        ])?;
        parse_history(&log)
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
        let bytes = self.run(args.into_iter().chain([
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--numstat",
            "-z",
            "--",
        ]))?;
        Ok(parse_numstat(&bytes))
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
        let args: &[&str] = match change.area {
            Area::Working => &[],
            Area::Staged => &["--cached"],
            Area::Untracked => &["--no-index"],
            Area::Conflicted => bail!("Resolve this conflict outside GitUI, then refresh."),
        };
        let untracked = change.area == Area::Untracked;
        let args = ["diff"]
            .into_iter()
            .chain(args.iter().copied())
            .chain(DIFF_OPTIONS)
            .chain(["--"])
            .map(OsStr::new)
            .chain(untracked.then_some(OsStr::new("/dev/null")))
            .chain([change.file.path.as_os_str()]);
        Ok(text(&finish(command(self.root(), args)?, untracked)?))
    }

    pub fn change_index(&self, change: &Change) -> Result<()> {
        let args: &[&str] = match change.action() {
            Some(IndexAction::Stage) => &["add", "--"],
            Some(IndexAction::Unstage) if self.has_head()? => &["restore", "--staged", "--"],
            Some(IndexAction::Unstage) => &["rm", "--cached", "-f", "--"],
            None => bail!("Resolve the conflict before changing the index."),
        };
        self.run(
            args.iter()
                .map(OsStr::new)
                .chain([change.file.path.as_os_str()]),
        )?;
        Ok(())
    }

    pub fn commit(&self, message: &str) -> Result<()> {
        ensure!(!message.trim().is_empty(), "Enter a commit message.");
        self.run(["commit", "-m", message])?;
        Ok(())
    }

    fn has_head(&self) -> Result<bool> {
        let output = command(self.root(), ["rev-parse", "--verify", "--quiet", "HEAD"])?;
        if output.status.code() == Some(1) {
            return Ok(false);
        }
        finish(output, false)?;
        Ok(true)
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
            Some(time),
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
            date: text(date),
            time: text(time),
            author: text(author),
            author_email: text(author_email),
            subject: text(subject),
            files,
        });
    }
    Ok(commits)
}

fn parse_numstat(bytes: &[u8]) -> HashMap<PathBuf, LineStats> {
    bytes
        .split(|&byte| byte == 0)
        .filter_map(|field| {
            let mut fields = field.splitn(3, |&byte| byte == b'\t');
            let additions = std::str::from_utf8(fields.next()?).ok()?.parse().ok()?;
            let deletions = std::str::from_utf8(fields.next()?).ok()?.parse().ok()?;
            Some((
                git_path(fields.next()?),
                LineStats {
                    additions,
                    deletions,
                },
            ))
        })
        .collect()
}

fn git_path(bytes: &[u8]) -> PathBuf {
    PathBuf::from(OsStr::from_bytes(bytes))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn command(directory: &Path, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Result<Output> {
    Command::new("git")
        .current_dir(directory)
        .args(["--no-pager", "--literal-pathspecs"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .context("Could not run Git")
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
