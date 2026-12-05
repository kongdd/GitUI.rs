use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::storage;

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    pub locations_width: f32,
    pub commits_width: f32,
    pub show_locations: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            locations_width: 158.,
            commits_width: 324.,
            show_locations: true,
        }
    }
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
