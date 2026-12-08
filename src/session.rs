use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::storage;

#[derive(Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct Session {
    pub projects: Vec<PathBuf>,
    pub active: Option<PathBuf>,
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
