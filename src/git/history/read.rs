use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    io::ErrorKind,
};

use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, FixedOffset};

use super::HistoryFilter;
use crate::git::{ChangedFile, Repository, diff::FIND_RENAMES, git_output_path, git_path, text};

pub(in crate::git) const HISTORY_LIMIT: usize = 80;

#[derive(Clone, PartialEq, Eq)]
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

#[derive(Clone, PartialEq, Eq)]
pub struct Reference {
    pub name: String,
    pub(super) target: String,
    pub(super) tag_object: Option<String>,
    pub(super) upstream: bool,
}

impl Reference {
    pub fn points_to(&self, commit: &CommitSummary) -> bool {
        self.target == commit.id
    }
}

struct BranchTips<'a> {
    visible: BTreeSet<&'a str>,
    hidden: BTreeSet<&'a str>,
}

impl<'a> BranchTips<'a> {
    fn new(filter: &HistoryFilter, head: Option<&'a str>, locations: &'a [RefGroup]) -> Self {
        let mut visible: BTreeSet<_> = head.into_iter().collect();
        let mut hidden = BTreeSet::new();
        for group in locations.iter().filter(|group| group.supports_visibility()) {
            for reference in &group.refs {
                let tips =
                    if filter.is_hidden(group, reference) { &mut hidden } else { &mut visible };
                tips.insert(reference.target.as_str());
            }
        }
        hidden.retain(|tip| !visible.contains(tip));
        Self { visible, hidden }
    }

    fn project(&self, cached: &[CommitSummary]) -> Option<Vec<CommitSummary>> {
        let by_id: HashMap<_, _> = cached.iter().map(|commit| (commit.id(), commit)).collect();
        let visible = walk_cached(&by_id, self.visible.iter().copied(), false)?;
        let protected = walk_cached(&by_id, self.visible.iter().copied(), true)?;
        let hidden = self.hidden.iter().copied().filter(|tip| !protected.contains(tip));
        let masked = walk_cached(&by_id, hidden, false)?;
        Some(
            cached
                .iter()
                .filter(|commit| {
                    let id = commit.id();
                    visible.contains(id) && (!masked.contains(id) || protected.contains(id))
                })
                .cloned()
                .collect(),
        )
    }
}

fn walk_cached<'a>(
    commits: &HashMap<&str, &'a CommitSummary>,
    tips: impl IntoIterator<Item = &'a str>,
    first_parent: bool,
) -> Option<HashSet<&'a str>> {
    let mut pending: Vec<_> = tips.into_iter().collect();
    let mut seen = HashSet::new();
    while let Some(id) = pending.pop() {
        if seen.insert(id) {
            let parents = &commits.get(id)?.parents;
            let parents = if first_parent { &parents[..parents.len().min(1)] } else { parents };
            pending.extend(parents.iter().map(String::as_str));
        }
    }
    Some(seen)
}

impl Repository {
    pub fn recent_commits(&self) -> Result<Vec<CommitSummary>> {
        if !self.has_head()? {
            return Ok(Vec::new());
        }
        self.log_commits(["HEAD"])
    }

    pub fn head_summary(&self) -> Result<Option<CommitSummary>> {
        match self.commit_summary("HEAD") {
            Ok(commit) => Ok(Some(commit)),
            Err(_) if !self.has_head()? => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn commit_summary(&self, id: &str) -> Result<CommitSummary> {
        self.log_commits(["--no-walk", id])?
            .pop()
            .with_context(|| format!("Missing Git commit {id}"))
    }

    pub fn shallow_boundary(&self) -> Result<Vec<u8>> {
        if let Some(ssh) = &self.ssh {
            return ssh.worktree_output(
                self.root(),
                &[],
                r#"
file=$(git rev-parse --path-format=absolute --git-path shallow && printf .) || exit
file=${file%??}
if [ -e "$file" ]; then cat <"$file"; fi
"#,
                None,
            );
        }
        let path = git_output_path(&self.run([
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "shallow",
        ])?)?;
        match fs::read(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
            result => result.context("Could not read Git shallow boundary"),
        }
    }

    pub fn commit_count(&self) -> Result<usize> {
        let count = self.run([
            "rev-list",
            "--count",
            "--branches",
            "--remotes",
            "--tags",
            "--ignore-missing",
            "HEAD",
            "--",
        ])?;
        text(&count).trim().parse().context("Invalid Git commit count")
    }

    pub fn branch_history(&self) -> Result<(Vec<CommitSummary>, Option<String>)> {
        self.filtered_history(&HistoryFilter::default())
    }

    /// Reuse loaded summaries from an unsearched history snapshot, in topological order.
    pub fn visible_history(
        &self,
        filter: &HistoryFilter,
        head: Option<&str>,
        locations: &[RefGroup],
        cached: &[CommitSummary],
    ) -> Result<Vec<CommitSummary>> {
        let through = filter
            .through
            .as_ref()
            .and_then(|(title, name)| RefGroup::find_ref(locations, title, name))
            .map(|reference| reference.target.as_str());
        let mut tips = BranchTips::new(filter, head, locations);
        if let Some(id) = through {
            tips.visible.insert(id);
            tips.hidden.remove(id);
        }
        if tips.visible.is_empty() {
            return Ok(Vec::new());
        }
        // A missing tip or parent means the cached window cannot answer the filter alone.
        if through.is_none()
            && !cached.is_empty()
            && let Some(commits) = tips.project(cached)
        {
            return Ok(commits);
        }

        let BranchTips { visible, mut hidden } = tips;
        let protected = if hidden.is_empty() {
            String::new()
        } else {
            text(
                &self.run(
                    ["rev-list", "--first-parent"]
                        .into_iter()
                        .chain(visible.iter().copied())
                        .chain(["--"]),
                )?,
            )
        };
        let protected: HashSet<_> = protected.lines().collect();
        // A hidden ref on a visible first-parent chain has no separate lane to hide.
        hidden.retain(|tip| !protected.contains(tip));
        if through.is_none() && hidden.is_empty() && cached.is_empty() {
            return self.log_commits(visible);
        }

        let masked = if hidden.is_empty() {
            String::new()
        } else {
            text(&self.run(["rev-list"].into_iter().chain(hidden).chain(["--"]))?)
        };
        let masked: HashSet<_> = masked.lines().filter(|id| !protected.contains(id)).collect();
        let limit =
            through.is_none().then(|| format!("--max-count={}", HISTORY_LIMIT + masked.len()));
        let ordered = text(
            &self.run(
                ["rev-list", "--topo-order"]
                    .into_iter()
                    .chain(limit.as_deref())
                    .chain(visible)
                    .chain(["--"]),
            )?,
        );
        let ids = ordered.lines().filter(|id| !masked.contains(id));
        let count = match through {
            Some(target) => {
                let index = ids
                    .clone()
                    .position(|id| id == target)
                    .context("Reference does not point to a commit.")?;
                HISTORY_LIMIT.max(index + 1)
            }
            None => HISTORY_LIMIT,
        };
        self.log_missing(ids.take(count), cached)
    }

    fn log_missing<'a>(
        &self,
        ids: impl Iterator<Item = &'a str>,
        cached: &[CommitSummary],
    ) -> Result<Vec<CommitSummary>> {
        let ids: Vec<_> = ids.collect();
        let cached: HashMap<_, _> = cached.iter().map(|commit| (commit.id(), commit)).collect();
        let missing: Vec<_> = ids.iter().copied().filter(|id| !cached.contains_key(id)).collect();
        let mut added = HashMap::new();
        for batch in missing.chunks(HISTORY_LIMIT) {
            let revisions = ["--no-walk=unsorted"].into_iter().chain(batch.iter().copied());
            for commit in self.log_commits(revisions)? {
                added.insert(commit.id().to_owned(), commit);
            }
        }
        ids.into_iter()
            .map(|id| {
                cached
                    .get(id)
                    .copied()
                    .cloned()
                    .or_else(|| added.remove(id))
                    .with_context(|| format!("Missing Git commit {id}"))
            })
            .collect()
    }

    pub(super) fn log_commits<'a>(
        &self,
        revisions: impl IntoIterator<Item = &'a str>,
    ) -> Result<Vec<CommitSummary>> {
        let limit = format!("--max-count={HISTORY_LIMIT}");
        let args = [
            "log",
            &limit,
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
        let revisions = revisions.into_iter().map(|revision| revision);
        parse_history(&self.run(args.into_iter().chain(revisions).chain(["--"]))?)
    }

    pub fn locations(&self) -> Result<Vec<RefGroup>> {
        let refs = text(&self.run([
            "for-each-ref",
            "--sort=-version:refname",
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
                            tag_object: (!peeled.is_empty()).then(|| id.to_owned()),
                            upstream: !upstream.is_empty(),
                        })
                    })
                    .collect(),
            })
            .map(|mut group| {
                if !group.is_tags() {
                    group.refs.sort_unstable_by(|a, b| a.name.cmp(&b.name));
                }
                group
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

pub(in crate::git) fn read_changed_file<'a>(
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
