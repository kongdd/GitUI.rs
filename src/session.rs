use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{
    git::{Repository, ssh::SshLocation},
    storage,
};

#[derive(Clone, Debug, Deserialize, Hash, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum ProjectLocation {
    Local(PathBuf),
    Ssh { ssh: SshLocation },
}

impl From<PathBuf> for ProjectLocation {
    fn from(path: PathBuf) -> Self {
        Self::Local(path)
    }
}

impl From<&Repository> for ProjectLocation {
    fn from(repo: &Repository) -> Self {
        match SshLocation::from_repository(repo) {
            Some(ssh) => Self::Ssh { ssh },
            None => Self::Local(repo.root().to_owned()),
        }
    }
}

impl ProjectLocation {
    pub fn ssh_location(&self) -> Option<&SshLocation> {
        match self {
            Self::Ssh { ssh } => Some(ssh),
            Self::Local(_) => None,
        }
    }

    pub fn local_path(&self) -> Option<&Path> {
        match self {
            Self::Local(path) => Some(path),
            Self::Ssh { .. } => None,
        }
    }
}

#[derive(Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct Session {
    pub projects: Vec<ProjectLocation>,
    pub active: Option<ProjectLocation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_ssh: Option<SshLocation>,
}

impl Session {
    pub fn ssh_to_warm(&self) -> Option<&SshLocation> {
        let mut hosts = self.projects.iter().filter_map(ProjectLocation::ssh_location);
        let recent =
            self.active.as_ref().and_then(ProjectLocation::ssh_location).or(self.last_ssh.as_ref());
        if let Some(recent) = recent {
            return hosts.find(|ssh| ssh.same_host(recent));
        }
        // Older sessions did not record the last host. Only infer it if unambiguous.
        let first = hosts.next()?;
        hosts.all(|ssh| ssh.same_host(first)).then_some(first)
    }

    #[cfg(windows)]
    pub fn path() -> Option<PathBuf> {
        storage::windows_path("session.json")
    }

    #[cfg(not(windows))]
    pub fn path() -> Option<PathBuf> {
        Some(
            std::env::home_dir()?
                .join("Library/Application Support/io.github.kongdd.gitui/session.json"),
        )
    }

    pub fn load(path: &Path) -> Result<Self> {
        storage::load(path)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        storage::save(path, self)
    }
}
