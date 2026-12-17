use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Result, bail};
use percent_encoding::{CONTROLS, percent_encode};
use serde::{Deserialize, Serialize};

use crate::{
    ai::AiSettings,
    git::{ChangeGroup, ChangedFile, LineStats, Repository, Status, history::HistoryFilter},
    repository_app::RepositoryApps,
    storage,
};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    pub locations_width: f32,
    pub commits_width: f32,
    pub show_locations: bool,
    pub file_tree_indent: u32,
    pub file_row_height: u32,
    pub count_svg_lines: bool,
    pub show_svg_code: bool,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub flat_file_lists: BTreeSet<String>,
    pub repository_apps: RepositoryApps,
    pub ai: AiSettings,
    pub ci_scope: CiScope,
    pub ssh_refresh_seconds: u32,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub hidden_branches: BTreeMap<String, BTreeSet<String>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            locations_width: 171.,
            commits_width: 324.,
            show_locations: true,
            file_tree_indent: 16,
            file_row_height: DEFAULT_FILE_ROW_HEIGHT,
            count_svg_lines: false,
            show_svg_code: true,
            flat_file_lists: BTreeSet::new(),
            repository_apps: RepositoryApps::default(),
            ai: AiSettings::default(),
            ci_scope: CiScope::default(),
            ssh_refresh_seconds: 60,
            hidden_branches: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CiScope {
    Off,
    Hours24,
    Days3,
    Days7,
    Commits5,
    Commits10,
    #[default]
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
    pub fn show_image_patch(&self, path: &Path) -> bool {
        self.show_svg_code || !is_svg(path)
    }

    pub fn line_stats(&self, file: &ChangedFile) -> Option<LineStats> {
        line_stats(file, self.count_svg_lines)
    }

    pub fn total_lines<'a>(
        &self,
        files: impl IntoIterator<Item = &'a ChangedFile>,
    ) -> Option<LineStats> {
        total_lines(files, self.count_svg_lines)
    }

    pub fn group_lines(&self, status: &Status, group: &ChangeGroup) -> Option<LineStats> {
        self.total_lines(group.indices.iter().map(|&index| &status.changes[index].file))
    }

    pub fn tree_indent(&self) -> f32 {
        self.file_tree_indent.clamp(MIN_TREE_INDENT, MAX_TREE_INDENT) as f32
    }

    pub fn file_row_height(&self) -> f32 {
        self.file_row_height.clamp(MIN_FILE_ROW_HEIGHT, MAX_FILE_ROW_HEIGHT) as f32
    }

    pub fn tree_view(&self, repo: &Repository) -> bool {
        !self.flat_file_lists.contains(&repository_key(repo))
    }

    pub fn toggle_tree_view(&mut self, repo: &Repository) -> bool {
        let key = repository_key(repo);
        if self.flat_file_lists.remove(&key) {
            return true;
        }
        self.flat_file_lists.insert(key);
        false
    }

    pub fn history_filter(&self, repo: &Repository) -> HistoryFilter {
        let hidden = self.hidden_branches.get(&repository_key(repo)).cloned().unwrap_or_default();
        HistoryFilter { hidden, ..HistoryFilter::default() }
    }

    pub fn set_hidden_branches(&mut self, repo: &Repository, hidden: &BTreeSet<String>) {
        let key = repository_key(repo);
        if hidden.is_empty() {
            self.hidden_branches.remove(&key);
        } else {
            self.hidden_branches.insert(key, hidden.clone());
        }
    }

    pub fn ssh_refresh_interval(&self) -> Option<Duration> {
        (self.ssh_refresh_seconds != 0)
            .then(|| Duration::from_secs(self.ssh_refresh_seconds.into()))
    }

    #[cfg(windows)]
    pub fn path() -> Option<PathBuf> {
        storage::windows_path("settings.json")
    }

    #[cfg(not(windows))]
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

fn is_svg(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
}

pub fn line_stats(file: &ChangedFile, count_svg_lines: bool) -> Option<LineStats> {
    (count_svg_lines || !is_svg(&file.path)).then_some(file.stats).flatten()
}

pub fn total_lines<'a>(
    files: impl IntoIterator<Item = &'a ChangedFile>,
    count_svg_lines: bool,
) -> Option<LineStats> {
    files.into_iter().filter_map(|file| line_stats(file, count_svg_lines)).reduce(|a, b| {
        LineStats { additions: a.additions + b.additions, deletions: a.deletions + b.deletions }
    })
}

const MIN_TREE_INDENT: u32 = 4;
const MAX_TREE_INDENT: u32 = 32;

pub const DEFAULT_FILE_ROW_HEIGHT: u32 = 22;
const MIN_FILE_ROW_HEIGHT: u32 = 20;
const MAX_FILE_ROW_HEIGHT: u32 = 48;

pub fn parse_tree_indent(value: &str) -> Result<u32> {
    parse_pixels(value, "indent", MIN_TREE_INDENT, MAX_TREE_INDENT)
}

pub fn parse_file_row_height(value: &str) -> Result<u32> {
    parse_pixels(value, "row height", MIN_FILE_ROW_HEIGHT, MAX_FILE_ROW_HEIGHT)
}

fn parse_pixels(value: &str, name: &str, min: u32, max: u32) -> Result<u32> {
    let Ok(pixels) = value.trim().parse::<u32>() else {
        bail!("Enter a whole number of pixels.");
    };
    if !(min..=max).contains(&pixels) {
        bail!("Set {name} to a value between {min} and {max} pixels.");
    }
    Ok(pixels)
}

fn repository_key(repo: &Repository) -> String {
    const PATH_ESCAPE: &percent_encoding::AsciiSet = &CONTROLS.add(b'%');
    repo.ssh_label().unwrap_or_else(|| {
        percent_encode(repo.root().as_os_str().as_encoded_bytes(), PATH_ESCAPE).to_string()
    })
}
