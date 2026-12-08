use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{ai::AiSettings, repository_app::RepositoryApps, storage};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    pub locations_width: f32,
    pub commits_width: f32,
    pub show_locations: bool,
    pub repository_apps: RepositoryApps,
    pub ai: AiSettings,
    pub ci_scope: CiScope,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            locations_width: 158.,
            commits_width: 324.,
            show_locations: true,
            repository_apps: RepositoryApps::default(),
            ai: AiSettings::default(),
            ci_scope: CiScope::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CiScope {
    Off,
    #[default]
    Hours24,
    Days3,
    Days7,
    Commits5,
    Commits10,
    Commits20,
}

impl CiScope {
    pub const ALL: [Self; 7] = [
        Self::Off,
        Self::Hours24,
        Self::Days3,
        Self::Days7,
        Self::Commits5,
        Self::Commits10,
        Self::Commits20,
    ];
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        Some(std::env::home_dir()?.join(".config/gitui/settings.json"))
    }

    pub fn load(path: &Path) -> Result<Self> {
        storage::load(path)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        storage::save(path, self)
    }
}
