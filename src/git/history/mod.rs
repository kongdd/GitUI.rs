use std::{collections::BTreeMap, ffi::OsStr};

use anyhow::{Context, Result, ensure};

use super::{CommitSummary, RefGroup, Reference, Repository, Status, finish, text};

mod edit;
mod filter;
pub(super) mod read;
mod tag;

pub use edit::{EditPlan, HistoryEdit, HistoryOperation, can_stage_commit_file, history_edits};
pub use filter::{BranchSearch, HistoryFilter, RefScope};
pub use tag::TagAction;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetMode {
    Soft,
    Mixed,
    Keep,
    Hard,
}

impl ResetMode {
    pub const ALL: [Self; 4] = [Self::Soft, Self::Mixed, Self::Keep, Self::Hard];

    fn flag(self) -> &'static str {
        match self {
            Self::Soft => "--soft",
            Self::Mixed => "--mixed",
            Self::Keep => "--keep",
            Self::Hard => "--hard",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitAction {
    Checkout,
    Revert,
    CherryPick,
    Copy,
    CreateBranch,
    CreateTag,
    EditMessage,
    Reset(ResetMode),
}

impl CommitAction {
    pub fn shows(
        self,
        commit: Option<&CommitSummary>,
        head: Option<&str>,
        status: &Status,
    ) -> bool {
        let Some(commit) = commit else { return false };
        match self {
            Self::Revert | Self::CherryPick => head.is_some() && commit.parents.len() <= 1,
            Self::EditMessage => head == Some(commit.id()),
            Self::Reset(_) => status.local_branch().is_some(),
            _ => true,
        }
    }

    pub fn enabled(self, id: &str, head: Option<&str>) -> bool {
        self != Self::CherryPick || head != Some(id)
    }

    fn needs_current_head(self) -> bool {
        matches!(self, Self::Revert | Self::CherryPick | Self::EditMessage | Self::Reset(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchAction {
    Checkout,
    CreateLocal,
    Delete,
    ForceDelete,
    Rename,
    Copy,
    SetUpstream,
    UnsetUpstream,
    Search,
}

impl BranchAction {
    pub const MENU: [Self; 8] = [
        Self::CreateLocal,
        Self::Checkout,
        Self::Delete,
        Self::Rename,
        Self::Copy,
        Self::SetUpstream,
        Self::UnsetUpstream,
        Self::Search,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchDelete {
    Deleted,
    NotFullyMerged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryBranch {
    pub name: String,
    pub id: String,
    pub remote: bool,
    upstream: bool,
}

impl HistoryBranch {
    fn namespace(&self) -> &'static str {
        branch_namespace(self.remote)
    }

    fn reference(&self) -> String {
        format!("{}{}", self.namespace(), self.name)
    }

    pub fn remote_parts<'a>(
        &'a self,
        remotes: impl Iterator<Item = &'a str>,
    ) -> Option<(&'a str, &'a str)> {
        remotes
            .filter_map(|remote| {
                let name = self.name.strip_prefix(remote)?.strip_prefix('/')?;
                Some((remote, name))
            })
            .max_by_key(|(remote, _)| remote.len())
    }

    pub fn shows(&self, action: BranchAction, has_remotes: bool) -> bool {
        match action {
            BranchAction::CreateLocal => self.remote,
            BranchAction::Checkout | BranchAction::Delete | BranchAction::Copy => true,
            BranchAction::ForceDelete => !self.remote,
            BranchAction::SetUpstream => !self.remote && has_remotes,
            BranchAction::UnsetUpstream => !self.remote && self.upstream,
            _ => !self.remote,
        }
    }

    pub fn enabled(&self, action: BranchAction, current: Option<&str>) -> bool {
        self.enabled_in(action, current, false)
    }

    pub fn enabled_in(&self, action: BranchAction, current: Option<&str>, occupied: bool) -> bool {
        match action {
            BranchAction::Delete => self.remote || (current != Some(&self.name) && !occupied),
            BranchAction::ForceDelete => !self.remote && current != Some(&self.name) && !occupied,
            _ => true,
        }
    }
}

type RemoteBranches<'a> = BTreeMap<&'a str, Vec<(&'a str, &'a Reference)>>;

impl RefGroup {
    pub fn is_tags(&self) -> bool {
        self.title == "Tags"
    }

    pub fn is_remote(&self) -> bool {
        self.remote() == Some(true)
    }

    pub fn find_ref<'a>(groups: &'a [Self], title: &str, name: &str) -> Option<&'a Reference> {
        groups.iter().find(|group| group.title == title)?.refs.iter().find(|r| r.name == name)
    }

    pub fn find_tag<'a>(groups: &'a [Self], name: &str) -> Option<&'a Reference> {
        Self::find_ref(groups, "Tags", name)
    }

    pub fn commit_refs<'a>(
        groups: &'a [Self],
        commit: &'a CommitSummary,
    ) -> impl Iterator<Item = (&'a Self, &'a Reference)> {
        groups
            .iter()
            .filter(|group| group.is_tags())
            .chain(groups.iter().filter(|group| !group.is_tags()))
            .flat_map(move |group| {
                group
                    .refs
                    .iter()
                    .filter(move |reference| reference.points_to(commit))
                    .map(move |reference| (group, reference))
            })
    }

    pub fn remote_branches(&self) -> Option<RemoteBranches<'_>> {
        if self.remote() != Some(true) {
            return None;
        }
        let mut remotes = RemoteBranches::new();
        for reference in &self.refs {
            if let Some((remote, branch)) = reference.name.split_once('/') {
                remotes.entry(remote).or_default().push((branch, reference));
            }
        }
        Some(remotes)
    }

    fn remote(&self) -> Option<bool> {
        match self.title {
            "Branches" => Some(false),
            "Remotes" => Some(true),
            _ => None,
        }
    }

    pub fn supports_visibility(&self) -> bool {
        self.remote().is_some()
    }

    pub fn branch(&self, reference: &Reference) -> Option<HistoryBranch> {
        Some(HistoryBranch {
            remote: self.remote()?,
            name: reference.name.clone(),
            id: reference.target.clone(),
            upstream: reference.upstream,
        })
    }

    pub fn branches(&self) -> impl Iterator<Item = HistoryBranch> + '_ {
        self.refs.iter().filter_map(|reference| self.branch(reference))
    }
}

fn branch_namespace(remote: bool) -> &'static str {
    if remote { "refs/remotes/" } else { "refs/heads/" }
}

impl Repository {
    pub fn filtered_history(
        &self,
        filter: &HistoryFilter,
    ) -> Result<(Vec<CommitSummary>, Option<String>)> {
        let head = self.head_id()?;
        let commits = if let Some(search) = &filter.search {
            let reference = search.branch.reference();
            let tip = self.run(["rev-parse", "--verify", "--end-of-options", &reference]);
            let id =
                tip.map_or_else(|_| search.branch.id.clone(), |id| text(&id).trim_end().to_owned());
            self.log_commits(search.grep_args().iter().map(String::as_str).chain([id.as_str()]))?
        } else if filter.has_hidden() || filter.through.is_some() {
            self.visible_history(filter, head.as_deref(), &self.locations()?, &[])?
        } else {
            self.log_commits(["--branches", "--remotes"].into_iter().chain(head.as_deref()))?
        };
        Ok((commits, head))
    }

    pub fn commit_message(&self, id: &str) -> Result<String> {
        self.verify_commit(id)?;
        Ok(text(&self.run([
            "show",
            "-s",
            "--format=%B",
            "--no-notes",
            "--no-show-signature",
            id,
            "--",
        ])?)
        .trim_end_matches('\n')
        .to_owned())
    }

    pub fn act_on_commit(
        &self,
        action: CommitAction,
        id: &str,
        head: Option<&str>,
        branch: Option<&str>,
        value: &str,
    ) -> Result<()> {
        self.verify_commit(id)?;
        if action.needs_current_head() {
            ensure!(
                self.head_id()?.as_deref() == head && self.current_branch()?.as_deref() == branch,
                "HEAD or the current branch changed. Reopen the menu and try again."
            );
        }
        match action {
            CommitAction::Checkout => {
                self.run(["switch", "--no-recurse-submodules", "--detach", "--", id])?
            }
            CommitAction::Revert => self.run(["revert", "--no-edit", "--", id])?,
            CommitAction::CherryPick => {
                ensure!(action.enabled(id, head), "Cannot cherry-pick HEAD onto itself.");
                self.run(["cherry-pick", "--", id])?
            }
            CommitAction::CreateBranch => self.run(["branch", "--", value, id])?,
            CommitAction::CreateTag => self.run(["tag", "--no-sign", "--", value, id])?,
            CommitAction::EditMessage => {
                ensure!(
                    head == Some(id) && !value.trim().is_empty(),
                    "Select HEAD and enter a commit message."
                );
                return self.run_commit(&["commit", "--amend", "--only", "-m", value]);
            }
            CommitAction::Reset(mode) => {
                ensure!(branch.is_some(), "No current branch to reset.");
                self.run(["reset", mode.flag(), "--no-recurse-submodules", id, "--"])?
            }
            CommitAction::Copy => anyhow::bail!("Copy is a clipboard action."),
        };
        Ok(())
    }

    pub fn act_on_branch(
        &self,
        action: BranchAction,
        branch: &HistoryBranch,
        value: &str,
    ) -> Result<()> {
        self.verify_branch(branch)?;
        let reference = branch.reference();
        match (branch.remote, action) {
            (false, BranchAction::Checkout) => {
                self.run(["switch", "--no-recurse-submodules", "--no-guess", "--", &branch.name])?;
            }
            (true, BranchAction::Checkout) => {
                self.run(["switch", "--detach", "--no-recurse-submodules", "--", &reference])?;
            }
            (true, BranchAction::CreateLocal) => {
                self.run([
                    "switch",
                    "--no-recurse-submodules",
                    "--track",
                    "-c",
                    value,
                    "--",
                    &reference,
                ])?;
            }
            (false, BranchAction::Delete) => {
                ensure!(
                    self.delete_local_branch(branch, false)? == BranchDelete::Deleted,
                    "The branch {} is not fully merged.",
                    branch.name
                );
            }
            (false, BranchAction::ForceDelete) => {
                self.delete_local_branch(branch, true)?;
            }
            (true, BranchAction::Delete) => return self.delete_remote_branch(branch),
            (false, BranchAction::Rename) => {
                self.run(["branch", "-m", "--", &branch.name, value])?;
            }
            (false, BranchAction::SetUpstream) => {
                let upstream = self
                    .locations()?
                    .iter()
                    .flat_map(RefGroup::branches)
                    .find(|branch| branch.remote && branch.name == value)
                    .context("Enter the name of a remote-tracking branch, such as origin/main.")?;
                self.run([
                    "branch",
                    &format!("--set-upstream-to={}", upstream.reference()),
                    "--",
                    &branch.name,
                ])?;
            }
            (false, BranchAction::UnsetUpstream) => {
                self.run(["branch", "--unset-upstream", "--", &branch.name])?;
            }
            _ => anyhow::bail!("This action is not available for the selected branch."),
        };
        Ok(())
    }

    pub fn delete_branch(&self, branch: &HistoryBranch, force: bool) -> Result<BranchDelete> {
        ensure!(!branch.remote, "Only local branches support branch deletion.");
        self.verify_branch(branch)?;
        self.delete_local_branch(branch, force)
    }

    fn delete_local_branch(&self, branch: &HistoryBranch, force: bool) -> Result<BranchDelete> {
        ensure!(
            self.current_branch()?.as_deref() != Some(branch.name.as_str()),
            "Cannot delete the current branch: {}",
            branch.name
        );
        ensure!(
            !self.worktree_branches()?.iter().any(|name| name == &branch.name),
            "Cannot delete branch {}: it is checked out in another worktree.",
            branch.name
        );
        if force {
            self.force_delete_branch(branch)?;
        } else {
            // Let Git choose the merge target (upstream or HEAD) and reject unsafe deletes.
            let output = self.output_with(
                ["branch", "-d", "--", &branch.name],
                None,
                &[("LC_ALL", OsStr::new("C"))],
            )?;
            if !output.status.success() && text(&output.stderr).contains(" is not fully merged") {
                return Ok(BranchDelete::NotFullyMerged);
            }
            finish(output, false)?;
        }
        Ok(BranchDelete::Deleted)
    }

    fn force_delete_branch(&self, branch: &HistoryBranch) -> Result<()> {
        // Unlike branch -D, update-ref checks the confirmed tip while holding the ref lock.
        self.run(["update-ref", "--no-deref", "-d", &branch.reference(), &branch.id])?;

        // Match branch -D's cleanup without treating an unconfigured branch as an error.
        let section = format!("branch.{}", branch.name);
        let output = self.output_with(
            ["config", "--local", "--remove-section", &section],
            None,
            &[("LC_ALL", OsStr::new("C"))],
        )?;
        if !text(&output.stderr).starts_with("fatal: no such section: ") {
            finish(output, false).context("Branch deleted, but its configuration remains")?;
        }
        Ok(())
    }

    fn verify_branch(&self, branch: &HistoryBranch) -> Result<()> {
        self.verify_commit(&branch.id)?;
        let reference = branch.reference();
        let actual = self.run(["rev-parse", "--verify", "--end-of-options", &reference])?;
        ensure!(
            text(&actual).trim_end() == branch.id,
            "The branch moved. Reopen the menu and try again."
        );
        Ok(())
    }

    fn verify_commit(&self, id: &str) -> Result<()> {
        let actual =
            self.run(["rev-parse", "--verify", "--end-of-options", &format!("{id}^{{commit}}")])?;
        ensure!(text(&actual).trim_end() == id, "Expected a full commit hash.");
        Ok(())
    }

    fn delete_remote_branch(&self, branch: &HistoryBranch) -> Result<()> {
        let remotes = text(&self.run(["remote"])?);
        let (remote, name) =
            branch.remote_parts(remotes.lines()).context("The remote is no longer configured.")?;
        let mapping = format!("refs/heads/*:refs/remotes/{remote}/*");
        let specs = text(&self.run(["config", "--get-all", &format!("remote.{remote}.fetch")])?);
        ensure!(
            specs.trim_end().trim_start_matches('+') == mapping,
            "Remote deletion requires the standard fetch mapping."
        );
        let urls = text(&self.run(["remote", "get-url", "--push", "--all", "--", remote])?);
        ensure!(urls.lines().count() == 1, "Remote deletion requires a single push URL.");
        let reference = format!("refs/heads/{name}");
        let lease = format!("--force-with-lease={reference}:{}", branch.id);
        self.push_ref(remote, &format!(":{reference}"), Some(&lease))
    }
}
