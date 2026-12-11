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
}

impl Session {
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
