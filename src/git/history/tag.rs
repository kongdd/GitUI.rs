use anyhow::{Result, ensure};

use super::{CommitAction, Reference, Repository, text};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagAction {
    CreateBranch,
    Checkout,
    Delete,
    Push(String),
    Copy,
    DeleteRemote(String),
}

impl TagAction {
    pub fn menu(writable: bool, remotes: &[String]) -> Vec<Self> {
        if !writable {
            return vec![Self::Copy];
        }
        let mut actions = vec![Self::CreateBranch, Self::Checkout, Self::Delete];
        actions.extend(remotes.iter().cloned().map(Self::Push));
        actions.push(Self::Copy);
        actions.extend(remotes.iter().cloned().map(Self::DeleteRemote));
        actions
    }

    pub fn remote(&self) -> Option<&str> {
        match self {
            Self::Push(remote) | Self::DeleteRemote(remote) => Some(remote),
            _ => None,
        }
    }
}

impl Repository {
    pub fn act_on_tag(&self, action: TagAction, tag: &Reference, value: &str) -> Result<()> {
        self.local_root()?;
        let reference = format!("refs/tags/{}", tag.name);
        self.run(["check-ref-format", &reference])?;
        let object = tag.tag_object.as_deref().unwrap_or(&tag.target);
        let actual = self.run(["rev-parse", "--verify", "--end-of-options", &reference])?;
        ensure!(
            text(&actual).trim_end() == object,
            "The tag moved. Reopen the menu and try again."
        );
        if let Some(remote) = action.remote() {
            self.require_remote(remote)?;
        }
        match action {
            TagAction::CreateBranch => {
                self.act_on_commit(CommitAction::CreateBranch, &tag.target, None, None, value)
            }
            TagAction::Checkout => {
                self.act_on_commit(CommitAction::Checkout, &tag.target, None, None, "")
            }
            TagAction::Delete => {
                self.run(["update-ref", "--no-deref", "-d", &reference, object])?;
                Ok(())
            }
            TagAction::Push(remote) => {
                self.push_ref(&remote, &format!("{object}:{reference}"), None)
            }
            TagAction::Copy => anyhow::bail!("Copy is a clipboard action."),
            TagAction::DeleteRemote(remote) => {
                let urls =
                    text(&self.run(["remote", "get-url", "--push", "--all", "--", &remote])?);
                ensure!(urls.lines().count() == 1, "Remote deletion requires a single push URL.");
                let lease = format!("--force-with-lease={reference}:{object}");
                self.push_ref(&remote, &format!(":{reference}"), Some(&lease))
            }
        }
    }
}
