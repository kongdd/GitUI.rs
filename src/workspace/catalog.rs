use std::{collections::HashSet, sync::Arc};

use anyhow::Result;
use gitui_rs::git::{
    CommitMode, CommitSummary, PendingStats, RefGroup, Reference, Repository, Status, SyncTargets,
    history::{HistoryFilter, HistoryOperation},
};
use gitui_rs::history_graph::HistoryGraph;

use super::Page;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Catalog {
    pub(super) status: Arc<Status>,
    pub(super) pending_stats: PendingStats,
    pub(super) status_pending: bool,
    pub(super) locations: Arc<[RefGroup]>,
    pub(super) commits: Arc<[CommitSummary]>,
    pub(super) commit_count: Option<usize>,
    pub(super) history_loaded: bool,
    pub(super) history_cache: Option<Arc<[CommitSummary]>>,
    pub(super) graph: Arc<HistoryGraph>,
    pub(super) ancestors: Arc<HashSet<String>>,
    pub(super) head: Option<String>,
    pub(super) shallow_boundary: Arc<[u8]>,
    pub(super) operation: Option<HistoryOperation>,
    pub(super) filter: HistoryFilter,
    pub(super) has_remote_branches: bool,
    pub(super) author: Option<String>,
    pub(super) sync: Arc<SyncTargets>,
}

impl Catalog {
    pub(super) fn load(
        repo: &Repository,
        filter: HistoryFilter,
        previous: Option<&Self>,
    ) -> Result<Self> {
        Self::load_with_status(repo, filter, previous, Repository::status)
    }

    pub(super) fn load_with_status(
        repo: &Repository,
        filter: HistoryFilter,
        previous: Option<&Self>,
        read_status: fn(&Repository) -> Result<Status>,
    ) -> Result<Self> {
        let mut catalog = Self::load_metadata(repo, filter, read_status)?;
        // A tab switch must rescan the worktree, but usually the history has not moved.
        if let Some(cached) = previous.filter(|cached| {
            cached.history_loaded
                && cached.filter == catalog.filter
                && cached.locations == catalog.locations
        }) && cached.head == repo.head_id()?
            && *cached.shallow_boundary == repo.shallow_boundary()?
        {
            catalog.head = cached.head.clone();
            catalog.shallow_boundary = cached.shallow_boundary.clone();
            catalog.commits = cached.commits.clone();
            catalog.commit_count = cached.commit_count;
            catalog.graph = cached.graph.clone();
            catalog.ancestors = cached.ancestors.clone();
            catalog.history_cache = cached.history_cache.clone();
            catalog.history_loaded = true;
            Ok(catalog)
        } else {
            catalog.load_history(repo)
        }
    }

    fn load_metadata(
        repo: &Repository,
        mut filter: HistoryFilter,
        read_status: fn(&Repository) -> Result<Status>,
    ) -> Result<Self> {
        let (status, locations, operation, author, sync) = std::thread::scope(|scope| {
            let worker = repo.is_local().then(|| scope.spawn(|| read_status(repo)));
            let locations = repo.locations()?;
            let operation = repo.history_operation()?;
            let author = repo.author_identity().ok();
            let sync = repo.sync_targets()?;
            let status = match worker {
                Some(worker) => worker.join().expect("status worker panicked")?,
                None => read_status(repo)?,
            };
            Ok::<_, anyhow::Error>((status, locations, operation, author, sync))
        })?;
        if filter
            .through_tag
            .as_deref()
            .is_some_and(|tag| RefGroup::find_tag(&locations, tag).is_none())
        {
            filter.through_tag = None;
        }
        let has_remote_branches =
            locations.iter().any(|group| group.title == "Remotes" && !group.refs.is_empty());
        Ok(Self {
            status_pending: false,
            locations: locations.into(),
            operation,
            has_remote_branches,
            author,
            sync: Arc::new(sync),
            ..Self::new(status, filter)
        })
    }

    fn new(status: Status, filter: HistoryFilter) -> Self {
        Self {
            graph: Arc::new(HistoryGraph::new(&[], None)),
            pending_stats: status.pending_stats(),
            status_pending: true,
            status: Arc::new(status),
            locations: Arc::default(),
            commits: Arc::default(),
            commit_count: None,
            history_loaded: false,
            history_cache: None,
            ancestors: Arc::default(),
            head: None,
            shallow_boundary: Arc::default(),
            operation: None,
            filter,
            has_remote_branches: false,
            author: None,
            sync: Arc::default(),
        }
    }

    pub(super) fn load_initial(repo: &Repository, filter: HistoryFilter) -> Result<Self> {
        let mut catalog = Self::new(repo.status_header()?, filter);
        if let Some(commit) = repo.head_summary()? {
            catalog.head = Some(commit.id().to_owned());
            catalog.set_commits(repo, vec![commit])?;
        }
        Ok(catalog)
    }

    fn load_history(mut self, repo: &Repository) -> Result<Self> {
        self.shallow_boundary = repo.shallow_boundary()?.into();
        let (commits, head) = repo.filtered_history(&self.filter)?;
        self.head = head;
        self.set_commits(repo, commits)?;
        self.commit_count = Some(repo.commit_count()?);
        self.history_loaded = true;
        Ok(self)
    }

    fn set_commits(&mut self, repo: &Repository, commits: Vec<CommitSummary>) -> Result<()> {
        let head = self.head.as_deref();
        self.ancestors =
            Arc::new(repo.history_ancestors(&commits, head, self.filter.search.as_ref())?);
        self.graph = Self::history_graph(&commits, head, &self.filter);
        self.commits = commits.into();
        Ok(())
    }

    pub(super) fn allows_commit(&self, mode: CommitMode, message: &str) -> bool {
        !self.status_pending
            && mode.allows(self.status.commit_state(), self.head.is_some(), message)
    }

    fn shows_working_changes(&self) -> bool {
        self.status.has_changes() || self.operation == Some(HistoryOperation::Rebase)
    }

    pub(super) fn initial_page(&self) -> Page {
        if self.shows_working_changes() {
            Page::Working
        } else if self.filter.search.is_some() && !self.commits.is_empty() {
            Page::Commit(0)
        } else {
            self.graph.head.map_or(Page::Working, Page::Commit)
        }
    }

    pub(super) fn with_status(&self, status: Status) -> Self {
        Self { pending_stats: status.pending_stats(), status: Arc::new(status), ..self.clone() }
    }

    pub(super) fn with_visibility(&self, repo: &Repository, filter: HistoryFilter) -> Result<Self> {
        if !self.history_loaded {
            return Self { filter, ..self.clone() }.load_history(repo);
        }
        if filter.search.is_some() {
            return Ok(Self { filter, ..self.clone() });
        }
        let head = self.head.as_deref();
        let cached = self.history_cache.as_deref().unwrap_or(&self.commits);
        let commits = repo.visible_history(&filter, head, &self.locations, cached)?;
        Ok(Self {
            graph: Self::history_graph(&commits, head, &filter),
            ancestors: Arc::new(repo.history_ancestors(&commits, head, None)?),
            commits: commits.into(),
            history_cache: filter
                .has_hidden()
                .then(|| self.history_cache.as_ref().unwrap_or(&self.commits).clone()),
            filter,
            ..self.clone()
        })
    }

    fn history_graph(
        commits: &[CommitSummary],
        head: Option<&str>,
        filter: &HistoryFilter,
    ) -> Arc<HistoryGraph> {
        Arc::new(if filter.has_hidden() && filter.search.is_none() {
            HistoryGraph::visible(commits, head)
        } else {
            HistoryGraph::new(commits, head)
        })
    }

    pub(super) fn commit_refs(
        &self,
        index: usize,
    ) -> impl Iterator<Item = (&RefGroup, &Reference)> {
        let commit = &self.commits[index];
        RefGroup::commit_refs(&self.locations, commit)
            .filter(|(group, reference)| !self.filter.is_hidden(group, reference))
    }
}
