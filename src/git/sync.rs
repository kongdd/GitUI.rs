use anyhow::{Result, ensure};

use super::{Repository, finish, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncAction {
    Fetch,
    Pull,
    Push,
    ForcePush,
    ForcePushWithLease,
    PushNoVerify,
}

impl SyncAction {
    fn push_flag(self) -> Option<&'static str> {
        match self {
            Self::Push => None,
            Self::ForcePush => Some("--force"),
            Self::ForcePushWithLease => Some("--force-with-lease"),
            Self::PushNoVerify => Some("--no-verify"),
            Self::Fetch | Self::Pull => unreachable!(),
        }
    }
}

#[derive(Default, PartialEq, Eq)]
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
        let (remote, branch) = self.upstream_branch()?;
        Some(format!("{remote}/{branch}"))
    }

    pub(super) fn upstream_branch(&self) -> Option<(&str, &str)> {
        let upstream = self.upstream.as_ref()?;
        Some((&upstream.remote, upstream.branch.strip_prefix("refs/heads/")?))
    }
}

impl Repository {
    pub fn sync_targets(&self) -> Result<SyncTargets> {
        if !self.is_local() {
            return Ok(SyncTargets::default());
        }
        self.remote_targets()
    }

    pub(super) fn remote_targets(&self) -> Result<SyncTargets> {
        let remotes = text(&self.run(["remote"])?);
        let has_remotes = !remotes.is_empty();
        let upstream = if has_remotes { self.upstream(&remotes)? } else { None };
        Ok(SyncTargets { has_remotes, upstream })
    }

    fn upstream(&self, remotes: &str) -> Result<Option<Upstream>> {
        let output = self.output(["symbolic-ref", "--quiet", "HEAD"])?;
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
            .then(|| Upstream { local: local.into(), remote: remote.into(), branch: branch.into() })
        }))
    }

    pub fn sync(&self, action: SyncAction, expected: &SyncTargets) -> Result<()> {
        self.local_root()?;
        let current = self.sync_targets()?;
        ensure!(
            current.allows(action),
            "This branch has no remote upstream, or no remotes are configured."
        );
        if action == SyncAction::Fetch {
            self.run(["fetch", "--all", "--no-recurse-submodules"])?;
            return Ok(());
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
                Ok(())
            }
            SyncAction::Fetch => unreachable!(),
            action => self.push(&target, action),
        }
    }

    fn push(&self, target: &Upstream, action: SyncAction) -> Result<()> {
        let refspec = format!("{}:{}", target.local, target.branch);
        let options = ["push", "--no-mirror", "--no-follow-tags", "--recurse-submodules=no"];
        self.run(options.into_iter().chain(action.push_flag()).chain([
            "--",
            &target.remote,
            &refspec,
        ]))?;
        Ok(())
    }
}
