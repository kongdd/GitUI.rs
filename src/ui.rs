use std::{borrow::Cow, path::Path};

use chrono::{DateTime, FixedOffset, TimeZone};

pub fn history_time<Tz: TimeZone>(at: DateTime<FixedOffset>, now: &DateTime<Tz>) -> String {
    let local = at.with_timezone(&now.timezone()).naive_local();
    let format = if local.date() == now.date_naive() { "%H:%M" } else { "%b %-d, %H:%M" };
    local.format(format).to_string()
}

use crate::git::{Area, Change, RemovalAction, Repository};

pub fn repo_name(path: &Path) -> Cow<'_, str> {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy()
}

pub fn repo_tab_name(repo: &Repository) -> String {
    let name = repo_name(repo.root());
    match repo.ssh_hostname() {
        Some(host) if host.contains(':') => format!("[{host}]:{name}"),
        Some(host) => format!("{host}:{name}"),
        None => name.into_owned(),
    }
}

pub fn display_path(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(path) if path.as_os_str().is_empty() => "~".into(),
        Some(path) => format!("~/{}", path.display()),
        None => path.display().to_string(),
    }
}

pub fn tab_after_close(active: usize, closed: usize, remaining: usize) -> usize {
    (active - usize::from(closed < active)).min(remaining.saturating_sub(1))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sidebar {
    Locations,
    Commits,
}

impl Sidebar {
    pub fn fit_width(self, width: f32, viewport: f32) -> f32 {
        let (min, share) = match self {
            Self::Locations => (120., 0.25),
            Self::Commits => (200., 0.40),
        };
        width.clamp(min, (viewport * share).max(min))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChangeSelection {
    File(usize),
    Group(Area),
}

impl ChangeSelection {
    pub fn area(self, changes: &[Change]) -> Option<Area> {
        match self {
            Self::File(index) => changes.get(index).map(|change| change.area),
            Self::Group(area) => Some(area),
        }
    }

    pub fn removal(self, changes: &[Change]) -> Option<(RemovalAction, Vec<Change>)> {
        let files = self.files(changes);
        Some((files.first()?.area.removal_action()?, files))
    }

    pub fn files(self, changes: &[Change]) -> Vec<Change> {
        match self {
            Self::File(index) => changes.get(index).cloned().into_iter().collect(),
            Self::Group(area) => {
                changes.iter().filter(|change| change.area == area).cloned().collect()
            }
        }
    }
}

pub struct RemovalConfirmation<T>(Option<(ChangeSelection, Option<T>)>);

impl<T> Default for RemovalConfirmation<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> RemovalConfirmation<T> {
    pub fn is_armed(&self, selection: ChangeSelection) -> bool {
        matches!(self.0.as_ref(), Some((armed, Some(_))) if *armed == selection)
    }

    pub fn prepare(&mut self, selection: ChangeSelection) {
        self.0 = Some((selection, None));
    }

    pub fn complete(&mut self, selection: ChangeSelection, plan: T) {
        if matches!(self.0.as_ref(), Some((pending, None)) if *pending == selection) {
            self.arm(selection, plan);
        }
    }

    pub fn arm(&mut self, selection: ChangeSelection, plan: T) {
        self.0 = Some((selection, Some(plan)));
    }

    pub fn take(&mut self, selection: ChangeSelection) -> Option<T> {
        self.0.take().filter(|(armed, _)| *armed == selection).and_then(|(_, plan)| plan)
    }

    pub fn cancel(&mut self) -> bool {
        self.0.take().is_some()
    }
}

/// Pin a header only after its inline row crosses the pin line.
pub fn pinned_file_top(top: f32, bottom: f32, pin: f32, height: f32) -> Option<f32> {
    (top < pin && pin < bottom).then(|| pin.min(bottom - height))
}

pub enum FileDirection {
    Previous,
    Next,
}

pub fn step_detail_file(
    file: Option<usize>,
    count: usize,
    direction: FileDirection,
) -> Option<usize> {
    match (file, direction) {
        (Some(index), FileDirection::Previous) => index.checked_sub(1),
        (Some(index), FileDirection::Next) if index + 1 < count => Some(index + 1),
        (None, FileDirection::Next) if count > 0 => Some(0),
        _ => file,
    }
}
