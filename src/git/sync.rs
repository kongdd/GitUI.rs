use anyhow::{Result, ensure};

use super::{Repository, command, finish, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncAction {
    Fetch,
    Pull,
    Push,
    CheckPush,
}

#[derive(PartialEq, Eq)]
pub struct SyncTargets {
    has_remotes: bool,
    upstream: Option<Upstream>,
}

#[derive(PartialEq, Eq)]
struct Upstream {
    local: String,
    remote: String,
    branch: String,
}

impl SyncTargets {
    pub fn allows(&self, action: SyncAction) -> bool {
        match action {
            SyncAction::Fetch => self.has_remotes,
            _ => self.upstream.is_some(),
        }
    }

    pub fn upstream_label(&self) -> Option<String> {
        let upstream = self.upstream.as_ref()?;
        let branch = upstream.branch.strip_prefix("refs/heads/")?;
        Some(format!("{}/{branch}", upstream.remote))
    }
}

impl Repository {
    pub fn sync_targets(&self) -> Result<SyncTargets> {
        let remotes = text(&self.run(["remote"])?);
        let has_remotes = !remotes.is_empty();
        let upstream = if has_remotes {
            self.upstream(&remotes)?
        } else {
            None
        };
        Ok(SyncTargets {
            has_remotes,
            upstream,
        })
    }

    fn upstream(&self, remotes: &str) -> Result<Option<Upstream>> {
        let output = command(self.root(), ["symbolic-ref", "--quiet", "HEAD"])?;
        if output.status.code() == Some(1) {
            return Ok(None);
        }
        let head = text(&finish(output, false)?);
        let head = head.trim_end();
        let refs = text(&self.run([
            "for-each-ref",
            "--format=%(refname)%09%(upstream:remotename)%09%(upstream:remoteref)",
            "--",
            head,
        ])?);
        Ok(refs.lines().find_map(|line| {
            let (local, target) = line.split_once('\t')?;
            let (remote, branch) = target.split_once('\t')?;
            (local == head
                && remotes.lines().any(|name| name == remote)
                && branch.starts_with("refs/heads/"))
            .then(|| Upstream {
                local: local.into(),
                remote: remote.into(),
                branch: branch.into(),
            })
        }))
    }

    pub fn sync(&self, action: SyncAction, expected: &SyncTargets) -> Result<Option<String>> {
        let current = self.sync_targets()?;
        ensure!(
            current.allows(action),
            "This branch has no remote upstream, or no remotes are configured."
        );
        if action == SyncAction::Fetch {
            self.run(["fetch", "--all", "--no-recurse-submodules"])?;
            return Ok(None);
        }
        ensure!(
            current.upstream == expected.upstream,
            "The upstream changed. Refresh and try again."
        );
        let target = current.upstream.expect("sync requires an upstream");
        match action {
            SyncAction::Pull => {
                self.run([
                    "pull",
                    "--ff-only",
                    "--no-rebase",
                    "--no-squash",
                    "--no-autostash",
                    "--no-recurse-submodules",
                    "--",
                    &target.remote,
                    &target.branch,
                ])?;
                Ok(None)
            }
            SyncAction::Push | SyncAction::CheckPush => {
                self.push(&target, action == SyncAction::CheckPush)
            }
            SyncAction::Fetch => unreachable!(),
        }
    }

    fn push(&self, target: &Upstream, dry_run: bool) -> Result<Option<String>> {
        let refspec = format!("{}:{}", target.local, target.branch);
        let options = [
            "push",
            "--porcelain",
            "--no-mirror",
            "--no-follow-tags",
            "--recurse-submodules=no",
        ];
        let preview = dry_run
            .then_some(["--dry-run", "--no-verify"])
            .into_iter()
            .flatten();
        let output =
            self.run(
                options
                    .into_iter()
                    .chain(preview)
                    .chain(["--", &target.remote, &refspec]),
            )?;
        Ok(dry_run.then(|| {
            text(&output)
                .lines()
                .filter_map(|line| {
                    let (_, fields) = line.split_once('\t')?;
                    let (refs, status) = fields.split_once('\t')?;
                    Some(format!("{refs} {status}"))
                })
                .collect::<Vec<_>>()
                .join("\n")
        }))
    }
}
