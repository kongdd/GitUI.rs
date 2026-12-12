mod reword;
mod stage_file;

pub use stage_file::can_stage_commit_file;

use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fmt::Write as _,
    io::Write as _,
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};
use tempfile::NamedTempFile;

use super::{BranchSearch, CommitAction};
use crate::git::{CommitSummary, Repository, Status, finish, git_output_path, stdin_file, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryOperation {
    Rebase,
    Other,
}

impl HistoryOperation {
    pub(in crate::git) fn in_dir(dir: &Path) -> Option<Self> {
        if dir.join("rebase-merge").is_dir() || dir.join("rebase-apply/rebasing").is_file() {
            return Some(Self::Rebase);
        }
        OTHER_OPERATION_MARKERS.iter().any(|name| dir.join(name).exists()).then_some(Self::Other)
    }
}

const OTHER_OPERATION_MARKERS: &[&str] =
    &["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "sequencer", "rebase-apply", "BISECT_START"];
const REBASE_EDITOR: &str = "sh -c 'cat \"$GITUI_REBASE_TODO\" > \"$1\"' gitui";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryEdit {
    Message,
    Contents,
    SquashParent,
    Squash,
    Fixup,
    MoveUp,
    MoveDown,
    Drop,
}

impl HistoryEdit {
    const REBASE_ACTIONS: [Self; 7] = [
        Self::Contents,
        Self::SquashParent,
        Self::Squash,
        Self::Fixup,
        Self::MoveUp,
        Self::MoveDown,
        Self::Drop,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Message => "Edit Commit Message…",
            Self::Contents => "Edit Commit Contents",
            Self::SquashParent => "Squash with Parent",
            Self::Squash => "Squash Selected Commits",
            Self::Fixup => "Squash Selected Commits (Fixup)",
            Self::MoveUp => "Move Commit Up",
            Self::MoveDown => "Move Commit Down",
            Self::Drop => "Drop Selected Commits",
        }
    }

    fn oldest_affected(self, chain: &[&CommitSummary], selection: &[usize]) -> Option<usize> {
        let (&newest, &oldest) = (selection.first()?, selection.last()?);
        let single = selection.len() == 1;
        match self {
            Self::Contents if single => Some(oldest),
            Self::MoveUp if single && newest > 0 => Some(oldest),
            Self::SquashParent | Self::MoveDown if single && oldest + 1 < chain.len() => {
                Some(oldest + 1)
            }
            Self::Squash | Self::Fixup if !single && selection.len() == oldest - newest + 1 => {
                Some(oldest)
            }
            Self::Drop if selection.len() < chain.len() || !chain[oldest].parents.is_empty() => {
                Some(oldest)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct EditPlan {
    action: HistoryEdit,
    head: String,
    branch: Option<String>,
    rewrite: Rewrite,
}

#[derive(Clone, Debug)]
enum Rewrite {
    Message(String),
    Rebase { base: Option<String>, steps: Vec<(Step, String)> },
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Pick,
    Edit,
    Squash,
    Fixup,
    Drop,
}

/// Reword any ancestor of the checked-out branch. Other edits require a linear segment.
pub fn history_edits(
    commits: &[CommitSummary],
    head: Option<&str>,
    ancestors: &HashSet<String>,
    status: &Status,
    operation: Option<HistoryOperation>,
    selected: &[usize],
) -> Vec<EditPlan> {
    let Some(head) = head.filter(|_| operation.is_none()) else { return Vec::new() };
    let branch = status.local_branch().map(str::to_owned);
    let mut edits = Vec::new();
    if let [index] = selected
        && let Some(commit) = commits.get(*index)
        && (commit.id() == head || branch.is_some() && ancestors.contains(commit.id()))
    {
        edits.push(EditPlan {
            action: HistoryEdit::Message,
            head: head.to_owned(),
            branch: branch.clone(),
            rewrite: Rewrite::Message(commit.id().to_owned()),
        });
    }
    if branch.is_none() {
        return edits;
    }
    let chain = linear_history(commits, head);
    let positions = selected.iter().map(|&index| {
        let id = commits.get(index)?.id();
        chain.iter().position(|commit| commit.id() == id)
    });
    let Some(mut positions) = positions.collect::<Option<Vec<_>>>() else {
        return edits;
    };
    positions.sort_unstable();
    positions.dedup();
    edits.extend(HistoryEdit::REBASE_ACTIONS.into_iter().filter_map(|action| {
        let oldest = action.oldest_affected(&chain, &positions)?;
        Some(EditPlan {
            action,
            head: head.to_owned(),
            branch: branch.clone(),
            rewrite: Rewrite::Rebase {
                base: chain[oldest].parents.first().cloned(),
                steps: steps(action, &chain[..=oldest], &positions),
            },
        })
    }));
    edits
}

fn visible_ancestors(commits: &[CommitSummary], head: &str) -> HashSet<String> {
    let by_id: HashMap<_, _> = commits.iter().map(|commit| (commit.id(), commit)).collect();
    let mut found = HashSet::new();
    let mut pending = vec![head];
    while let Some(id) = pending.pop() {
        if let Some(commit) = by_id.get(id)
            && found.insert(id.to_owned())
        {
            pending.extend(commit.parents.iter().map(String::as_str));
        }
    }
    found
}

fn linear_history<'a>(commits: &'a [CommitSummary], head: &str) -> Vec<&'a CommitSummary> {
    let by_id: HashMap<_, _> = commits.iter().map(|commit| (commit.id(), commit)).collect();
    let mut chain = Vec::new();
    let mut next = Some(head);
    while let Some(commit) = next.and_then(|id| by_id.get(id)).filter(|c| c.parents.len() < 2) {
        chain.push(*commit);
        next = commit.parents.first().map(String::as_str);
    }
    chain
}

fn steps(
    action: HistoryEdit,
    chain: &[&CommitSummary],
    selection: &[usize],
) -> Vec<(Step, String)> {
    let mut steps: Vec<_> =
        chain.iter().map(|commit| (Step::Pick, commit.id().to_owned())).collect();
    let selected = selection[0];
    match action {
        HistoryEdit::Message => unreachable!(),
        HistoryEdit::Contents => steps[selected].0 = Step::Edit,
        HistoryEdit::SquashParent => steps[selected].0 = Step::Squash,
        HistoryEdit::Squash | HistoryEdit::Fixup => {
            for &index in &selection[..selection.len() - 1] {
                steps[index].0 =
                    if action == HistoryEdit::Fixup { Step::Fixup } else { Step::Squash };
            }
        }
        HistoryEdit::MoveUp => steps.swap(selected, selected - 1),
        HistoryEdit::MoveDown => steps.swap(selected, selected + 1),
        HistoryEdit::Drop => selection.iter().for_each(|&index| steps[index].0 = Step::Drop),
    }
    steps.reverse();
    steps
}

impl EditPlan {
    pub fn action(&self) -> HistoryEdit {
        self.action
    }

    pub fn worktree_blocker(&self, has_changes: bool) -> Option<&'static str> {
        (has_changes && self.action != HistoryEdit::Message)
            .then_some("Commit or stash changes for other edits")
    }
}

fn rebase_todo(steps: &[(Step, String)]) -> String {
    let mut todo = String::new();
    for (step, id) in steps {
        let command = match step {
            Step::Pick => "pick",
            Step::Edit => "edit",
            Step::Squash => "squash",
            Step::Fixup => "fixup",
            Step::Drop => "drop",
        };
        writeln!(todo, "{command} {id}").unwrap();
    }
    todo
}

impl Repository {
    pub fn history_ancestors(
        &self,
        commits: &[CommitSummary],
        head: Option<&str>,
        search: Option<&BranchSearch>,
    ) -> Result<HashSet<String>> {
        let Some(head) = head else { return Ok(HashSet::new()) };
        let Some(search) = search else { return Ok(visible_ancestors(commits, head)) };
        // Search can hide intervening parents, so ask Git which matches are reachable.
        let matching = self.run(
            ["rev-list"]
                .into_iter()
                .chain(search.grep_args().iter().map(String::as_str))
                .chain([head, "--"]),
        )?;
        let matching = text(&matching);
        let visible: HashSet<_> = commits.iter().map(CommitSummary::id).collect();
        Ok(matching.lines().filter(|id| visible.contains(id)).map(str::to_owned).collect())
    }

    pub fn history_operation(&self) -> Result<Option<HistoryOperation>> {
        if let Some(ssh) = &self.ssh {
            let markers = OTHER_OPERATION_MARKERS.iter().map(OsStr::new).collect::<Vec<_>>();
            let state = ssh.worktree_output(
                self.root(),
                &markers,
                r#"
dir=$(git rev-parse --absolute-git-dir && printf .) || exit
dir=${dir%??}
if [ -d "$dir/rebase-merge" ] || [ -f "$dir/rebase-apply/rebasing" ]; then
    printf rebase
    exit
fi
for name do
    if [ -e "$dir/$name" ]; then printf other; break; fi
done
"#,
                None,
            )?;
            return Ok(match state.as_slice() {
                b"rebase" => Some(HistoryOperation::Rebase),
                b"other" => Some(HistoryOperation::Other),
                _ => None,
            });
        }
        let path = self.run(["rev-parse", "--absolute-git-dir"])?;
        Ok(HistoryOperation::in_dir(&git_output_path(&path)?))
    }

    pub fn edit_history(&self, plan: &EditPlan, message: &str) -> Result<()> {
        self.verify_edit_target(plan)?;
        match &plan.rewrite {
            Rewrite::Message(id) if id == &plan.head => self.act_on_commit(
                CommitAction::EditMessage,
                id,
                Some(&plan.head),
                plan.branch.as_deref(),
                message,
            ),
            Rewrite::Message(id) => self.reword_history(plan, id, message),
            Rewrite::Rebase { base, steps } => {
                if let Some(reason) = plan.worktree_blocker(!self.changes()?.is_empty()) {
                    bail!("{reason}");
                }
                if base.is_none() {
                    self.require_full_history()?;
                }
                self.rebase_history(base.as_deref(), steps)
            }
        }
    }

    fn verify_edit_target(&self, plan: &EditPlan) -> Result<()> {
        self.verify_history_target(&plan.head, plan.branch.as_deref())
    }

    fn verify_history_target(&self, head: &str, branch: Option<&str>) -> Result<()> {
        ensure!(
            self.head_id()?.as_deref() == Some(head) && self.current_branch()?.as_deref() == branch,
            "HEAD or the current branch changed. Reopen the menu and try again."
        );
        ensure!(self.history_operation()?.is_none(), "Finish the current Git operation first.");
        Ok(())
    }

    fn require_full_history(&self) -> Result<()> {
        ensure!(
            self.run(["rev-parse", "--is-shallow-repository"])? == b"false\n",
            "Fetch the full history before rewriting the root commit."
        );
        Ok(())
    }

    fn reword_history(&self, plan: &EditPlan, id: &str, message: &str) -> Result<()> {
        let branch = plan.branch.as_deref().context("No current branch to rewrite.")?;
        let head = self.reword_ancestry(&plan.head, id, message)?;
        self.verify_edit_target(plan)?;
        self.run([
            "update-ref",
            "-m",
            "reword commit",
            &format!("refs/heads/{branch}"),
            &head,
            &plan.head,
        ])?;
        Ok(())
    }

    fn rebase_history(&self, base: Option<&str>, steps: &[(Step, String)]) -> Result<()> {
        let args = [
            "rebase",
            "--interactive",
            "--no-fork-point",
            "--no-rebase-merges",
            "--no-update-refs",
            "--no-autosquash",
            "--no-autostash",
            "--reapply-cherry-picks",
            "--empty=keep",
            "--reschedule-failed-exec",
            base.unwrap_or("--root"),
        ];
        let todo = rebase_todo(steps);
        let editor = ("GIT_EDITOR", OsStr::new("true"));
        let sequence_editor = ("GIT_SEQUENCE_EDITOR", OsStr::new(REBASE_EDITOR));
        let output = if let Some(ssh) = &self.ssh {
            let input = stdin_file(todo.as_bytes())?;
            ssh.rebase(self.root(), &args, input, &[editor, sequence_editor])?
        } else {
            let mut file = NamedTempFile::new()?;
            file.write_all(todo.as_bytes())?;
            let env = [editor, sequence_editor, ("GITUI_REBASE_TODO", file.path().as_os_str())];
            self.output_with(args, None, &env)?
        };
        finish(output, false)?;
        Ok(())
    }

    pub fn finish_history_rebase(&self, abort: bool) -> Result<()> {
        ensure!(
            self.history_operation()? == Some(HistoryOperation::Rebase),
            "No rebase in progress."
        );
        let args = ["rebase", if abort { "--abort" } else { "--continue" }];
        finish(self.output_with(args, None, &[("GIT_EDITOR", OsStr::new("true"))])?, false)?;
        Ok(())
    }
}
