use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, FixedOffset};

use super::HistoryFilter;
use crate::git::{ChangedFile, Repository, diff::FIND_RENAMES, git_path, text};

pub(in crate::git) const HISTORY_LIMIT: &str = "-80";

#[derive(PartialEq, Eq)]
pub struct CommitSummary {
    id: String,
    pub tree_id: String,
    pub parents: Vec<String>,
    pub authored_at: DateTime<FixedOffset>,
    pub author: String,
    pub author_email: String,
    pub subject: String,
    pub body: String,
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
    pub(super) target: String,
    pub(super) upstream: bool,
}

impl Reference {
    pub fn points_to(&self, commit: &CommitSummary) -> bool {
        self.target == commit.id
    }
}

impl Repository {
    pub fn recent_commits(&self) -> Result<Vec<CommitSummary>> {
        if !self.has_head()? {
            return Ok(Vec::new());
        }
        self.log_commits(["HEAD"])
    }

    pub fn branch_history(&self) -> Result<(Vec<CommitSummary>, Option<String>)> {
        self.filtered_history(&HistoryFilter::default())
    }

    pub(super) fn log_commits<'a>(
        &self,
        revisions: impl IntoIterator<Item = &'a str>,
    ) -> Result<Vec<CommitSummary>> {
        let args = [
            "log",
            HISTORY_LIMIT,
            "--topo-order",
            "-z",
            "--root",
            "--no-color",
            "--no-notes",
            "--no-show-signature",
            "--name-status",
            FIND_RENAMES,
            "--diff-merges=first-parent",
            "--format=%x00%H%x00%T%x00%P%x00%aI%x00%an%x00%ae%x00%s%x00%b",
        ];
        parse_history(&self.run(args.into_iter().chain(revisions).chain(["--"]))?)
    }

    pub fn locations(&self) -> Result<Vec<RefGroup>> {
        let refs = text(&self.run([
            "for-each-ref",
            "--format=%(refname)%09%(objectname)%09%(*objectname)%09%(symref)%09%(upstream)",
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ])?);
        Ok([("Branches", "refs/heads/"), ("Remotes", "refs/remotes/"), ("Tags", "refs/tags/")]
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
                        let symbolic = fields.next()?;
                        let upstream = fields.next()?;
                        symbolic.is_empty().then(|| Reference {
                            name,
                            target: if peeled.is_empty() { id } else { peeled }.to_owned(),
                            upstream: !upstream.is_empty(),
                        })
                    })
                    .collect(),
            })
            .collect())
    }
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
            Some(body),
        ] = std::array::from_fn(|_| fields.next())
        else {
            bail!("Incomplete Git commit record");
        };
        let mut files = Vec::new();
        // The empty field after name-status records is the next commit marker.
        while let Some(status) = fields.next().filter(|field| !field.is_empty()) {
            files.push(read_changed_file(status, &mut fields)?);
        }
        commits.push(CommitSummary {
            id: text(id),
            tree_id: text(tree_id),
            parents: text(parents).split_whitespace().map(str::to_owned).collect(),
            authored_at: DateTime::parse_from_rfc3339(&text(date))
                .context("Invalid Git author date")?,
            author: text(author),
            author_email: text(author_email),
            subject: text(subject),
            body: text(body).trim_end_matches('\n').to_owned(),
            files,
        });
    }
    Ok(commits)
}

fn read_changed_file<'a>(
    status: &[u8],
    fields: &mut impl Iterator<Item = &'a [u8]>,
) -> Result<ChangedFile> {
    let [code, score @ ..] = status.strip_prefix(b"\n").unwrap_or(status) else {
        bail!("Invalid changed-file status");
    };
    let old_path = if matches!(code, b'R' | b'C') {
        ensure!(!score.is_empty() && score.iter().all(u8::is_ascii_digit), "Invalid rename score");
        Some(git_path(fields.next().context("Missing original path")?)?)
    } else {
        ensure!(score.is_empty(), "Invalid changed-file status");
        None
    };
    let path = git_path(fields.next().context("Missing changed path")?)?;
    Ok(ChangedFile { path, old_path, code: char::from(*code), stats: None })
}
