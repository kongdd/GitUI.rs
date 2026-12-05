use std::{borrow::Cow, path::Path};

pub fn repo_name(path: &Path) -> Cow<'_, str> {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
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
