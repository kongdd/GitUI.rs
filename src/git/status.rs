use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    path::PathBuf,
};

use anyhow::{Context, Result};

use super::{
    ChangedFile, CommitState, LineStats, Repository, diff::FIND_RENAMES, finish, git_path, text,
};

const PATH_STATUS: [&str; 6] = [
    "--no-optional-locks",
    "status",
    "--porcelain=v1",
    "-z",
    FIND_RENAMES,
    "--untracked-files=all",
];

#[derive(Clone, PartialEq, Eq)]
pub struct Status {
    pub branch: String,
    pub changes: Vec<Change>,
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
            (staged, unstaged) => {
                format!("{}, {}", label(staged, "staged"), label(unstaged, "unstaged"))
            }
        }
    }
}

impl Status {
    pub fn local_branch(&self) -> Option<&str> {
        (self.branch != "Detached HEAD").then_some(&self.branch)
    }

    pub fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }

    pub fn pending_stats(&self) -> PendingStats {
        let changes = self.changes.iter();
        PendingStats {
            total: ChangeStats {
                files: changes.clone().map(|c| &c.file.path).collect::<HashSet<_>>().len(),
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
            Some(ChangeGroup { area, indices, lines })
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
            .map(|change| rows.get(&(change.area, change.file.path.as_path())).copied())
            .collect()
    }

    pub fn preview_stage(&self, paths: &HashSet<PathBuf>) -> Self {
        let staged: HashSet<_> = self
            .changes
            .iter()
            .filter(|change| change.area == Area::Staged)
            .map(|change| &change.file.path)
            .collect();
        let changes = self
            .changes
            .iter()
            .filter_map(|change| {
                let mut next = change.clone();
                if paths.contains(&change.file.path) && change.action() == Some(IndexAction::Stage)
                {
                    if staged.contains(&change.file.path) {
                        return None;
                    }
                    next.area = Area::Staged;
                    if change.area == Area::Untracked {
                        next.file.code = 'A';
                    }
                }
                Some(next)
            })
            .collect();
        Self { branch: self.branch.clone(), changes }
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
    pub const ALL: [Self; 4] = [Self::Conflicted, Self::Working, Self::Untracked, Self::Staged];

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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IndexAction {
    Stage,
    Unstage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalAction {
    Discard,
    Delete,
}

impl Area {
    pub fn index_action(self) -> Option<IndexAction> {
        match self {
            Self::Working | Self::Untracked => Some(IndexAction::Stage),
            Self::Staged => Some(IndexAction::Unstage),
            Self::Conflicted => None,
        }
    }

    pub fn removal_action(self) -> Option<RemovalAction> {
        match self {
            Self::Working => Some(RemovalAction::Discard),
            Self::Untracked => Some(RemovalAction::Delete),
            Self::Staged | Self::Conflicted => None,
        }
    }
}

impl Change {
    pub fn action(&self) -> Option<IndexAction> {
        self.area.index_action()
    }
}

impl Repository {
    pub fn has_changes(&self) -> Result<bool> {
        let output = self.run([
            "--no-optional-locks",
            "status",
            "--porcelain=v1",
            "--no-renames",
            "--untracked-files=normal",
        ])?;
        Ok(!output.is_empty())
    }

    /// Read the branch without scanning the worktree.
    pub fn status_header(&self) -> Result<Status> {
        let branch = self.current_branch()?.unwrap_or_else(|| "Detached HEAD".into());
        Ok(Status { branch, changes: Vec::new() })
    }

    pub fn status_paths(&self) -> Result<Status> {
        if !self.is_local() {
            // Branch and paths come from one remote Git command. Do not walk upstream history.
            let args = branch_status_args();
            let output = self.output_with(args, None, &[("LC_ALL", OsStr::new("C"))])?;
            return parse_branch_status(&finish(output, false)?);
        }
        let mut status = self.status_header()?;
        status.changes = self.changes()?;
        Ok(status)
    }

    pub fn status(&self) -> Result<Status> {
        Ok(self.status_stats(self.status_paths()?))
    }

    pub fn status_stats(&self, status: Status) -> Status {
        let Status { branch, mut changes } = status;
        for (area, mode) in [(Area::Working, None), (Area::Staged, Some("--cached"))] {
            if changes.iter().any(|change| change.area == area)
                && let Ok(stats) = self.numstat(["diff"].into_iter().chain(mode))
            {
                for change in changes.iter_mut().filter(|change| change.area == area) {
                    change.file.stats = stats.get(&change.file.path).copied();
                }
            }
        }
        let paths: Vec<_> = changes
            .iter()
            .filter(|change| change.area == Area::Untracked)
            .map(|change| change.file.path.as_path())
            .collect();
        if let Ok(stats) = self.untracked_stats(&paths) {
            for change in changes.iter_mut().filter(|change| change.area == Area::Untracked) {
                change.file.stats = stats.get(&change.file.path).copied();
            }
        }
        Status { branch, changes }
    }

    pub(super) fn changes(&self) -> Result<Vec<Change>> {
        parse_status(&self.run(PATH_STATUS)?)
    }
}

pub(super) fn branch_status_args() -> impl Iterator<Item = &'static str> {
    PATH_STATUS.into_iter().chain(["--branch", "--no-ahead-behind"])
}

pub(super) fn parse_branch_status(bytes: &[u8]) -> Result<Status> {
    let mut fields = bytes.splitn(2, |&byte| byte == 0);
    let header = fields
        .next()
        .and_then(|line| line.strip_prefix(b"## "))
        .context("Missing Git status branch header")?;
    let paths = fields.next().context("Incomplete Git status branch header")?;
    let label = text(header);
    let branch = match label.as_str() {
        "HEAD (no branch)" => "Detached HEAD",
        branch => {
            let branch = branch
                .strip_prefix("No commits yet on ")
                .or_else(|| branch.strip_prefix("Initial commit on "))
                .unwrap_or(branch);
            branch.split_once("...").map_or(branch, |(local, _)| local)
        }
    };
    Ok(Status { branch: branch.to_owned(), changes: parse_status(paths)? })
}

fn parse_status(bytes: &[u8]) -> Result<Vec<Change>> {
    let mut changes = Vec::new();
    let mut records = bytes.split(|&byte| byte == 0);
    while let Some(entry) = records.next() {
        let [index, work, b' ', path @ ..] = entry else {
            continue;
        };
        let paired = |code| matches!(code, 'R' | 'C');
        // Porcelain -z puts the destination before the source.
        let old_path = if paired(char::from(*index)) || paired(char::from(*work)) {
            let Some(source) = records.next() else { break };
            Some(git_path(source)?)
        } else {
            None
        };
        let path = git_path(path)?;
        let mut add = |area, code| {
            let old_path = if paired(code) { old_path.clone() } else { None };
            changes.push(Change {
                file: ChangedFile { path: path.clone(), old_path, code, stats: None },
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
    Ok(changes)
}
