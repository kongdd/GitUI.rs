use std::{path::Path, process::Command};

use anyhow::{Context, Result, ensure};

use super::{Repository, finish, git_command, github::gh_path, text};

#[cfg(all(test, unix))]
#[path = "../../tests/git/sync.rs"]
mod tests;

// Append after the user's helpers. Never forward store/erase or retry a push.
fn local_sync(root: &Path, gh: Option<&Path>) -> Command {
    let mut git = git_command(root);
    if let Some(gh) = gh {
        git.env("GITUI_GH", gh).args([
            "-c",
            r#"credential.https://github.com.helper=!lookup() {
    [ "$1" = get ] || return 0
    GH_PROMPT_DISABLED=1 GH_DEBUG= "$GITUI_GH" auth git-credential get
}; lookup"#,
        ]);
    }
    git
}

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
    remotes: Vec<String>,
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
            SyncAction::Fetch => !self.remotes.is_empty(),
            _ => self.upstream.is_some(),
        }
    }

    pub fn remotes(&self) -> &[String] {
        &self.remotes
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
        let remotes = self.remotes()?;
        let upstream = if remotes.is_empty() { None } else { self.upstream(&remotes)? };
        Ok(SyncTargets { remotes, upstream })
    }

    pub(super) fn remotes(&self) -> Result<Vec<String>> {
        Ok(text(&self.run(["remote"])?).lines().map(str::to_owned).collect())
    }

    fn upstream(&self, remotes: &[String]) -> Result<Option<Upstream>> {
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
                && remotes.iter().any(|name| name == remote)
                && branch.starts_with("refs/heads/"))
            .then(|| Upstream { local: local.into(), remote: remote.into(), branch: branch.into() })
        }))
    }

    pub fn sync(&self, action: SyncAction, expected: &SyncTargets) -> Result<()> {
        let current = self.sync_targets()?;
        ensure!(
            current.allows(action),
            "This branch has no remote upstream, or no remotes are configured."
        );
        if action == SyncAction::Fetch {
            return self.sync_command(["fetch", "--all", "--no-recurse-submodules"]);
        }
        ensure!(
            current.upstream == expected.upstream,
            "The upstream changed. Refresh and try again."
        );
        let target = current.upstream.expect("sync requires an upstream");
        match action {
            SyncAction::Pull => self.sync_command([
                "pull",
                "--ff-only",
                "--no-rebase",
                "--no-squash",
                "--no-autostash",
                "--no-recurse-submodules",
                "--",
                &target.remote,
                &target.branch,
            ]),
            SyncAction::Fetch => unreachable!(),
            action => self.push(&target, action),
        }
    }

    fn push(&self, target: &Upstream, action: SyncAction) -> Result<()> {
        let refspec = format!("{}:{}", target.local, target.branch);
        self.push_ref(&target.remote, &refspec, action.push_flag())
    }

    pub fn push_tag(&self, name: &str, remote: &str) -> Result<()> {
        self.require_remote(remote)?;
        let reference = format!("refs/tags/{name}");
        self.run(["check-ref-format", &reference])?;
        self.push_ref(remote, &format!("{reference}:{reference}"), None)
    }

    pub(super) fn require_remote(&self, remote: &str) -> Result<()> {
        ensure!(self.remotes()?.iter().any(|name| name == remote), "Unknown remote: {remote}");
        Ok(())
    }

    pub(super) fn push_ref(&self, remote: &str, refspec: &str, flag: Option<&str>) -> Result<()> {
        let options = ["push", "--no-mirror", "--no-follow-tags", "--recurse-submodules=no"];
        self.sync_command(options.into_iter().chain(flag).chain(["--", remote, refspec]))
    }

    pub(super) fn sync_command<'a>(&self, args: impl IntoIterator<Item = &'a str>) -> Result<()> {
        let output = match &self.ssh {
            Some(ssh) => ssh.git_sync(self.root(), args)?,
            None => local_sync(self.root(), gh_path().ok().as_deref())
                .args(args)
                .output()
                .context("Could not run Git")?,
        };
        if output.status.success() {
            return Ok(());
        }
        let (stderr, stdout) = (text(&output.stderr), text(&output.stdout));
        let detail = [stderr.trim_end(), stdout.trim_end()];
        let detail = detail.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
        if stderr.contains("could not read Username for 'https://github.com'") {
            if let Some(ssh) = &self.ssh {
                anyhow::bail!(
                    "GitHub credentials unavailable on {}. Check `gh auth status --hostname github.com` \
                     in the non-interactive SSH session. The remote Git credential helper or keychain \
                     must be accessible without a prompt.\n{detail}",
                    ssh.host
                );
            }
            anyhow::bail!(
                "GitHub credentials unavailable on this computer. Run `gh auth login --hostname github.com` or configure a Git credential helper.\n{detail}"
            );
        }
        ensure!(!detail.is_empty(), "Git exited with {}", output.status);
        anyhow::bail!("{detail}")
    }
}
