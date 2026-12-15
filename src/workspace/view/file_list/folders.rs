use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsStr,
    path::PathBuf,
};

use gitui_rs::{
    git::{Area, Change, ChangedFile, LineStats},
    settings::line_stats,
};

use super::Row;

#[derive(Clone, Eq, Hash, PartialEq)]
pub(super) struct Folder {
    pub area: Option<Area>,
    pub path: PathBuf,
}

impl Folder {
    pub fn root(area: Option<Area>) -> Self {
        Self { area, path: PathBuf::new() }
    }

    pub fn changes(&self, changes: &[Change]) -> Vec<Change> {
        changes
            .iter()
            .filter(|change| {
                Some(change.area) == self.area
                    && change.file.path.parent().is_some_and(|dir| dir.starts_with(&self.path))
            })
            .cloned()
            .collect()
    }
}

pub(super) struct FolderRow {
    pub folder: Folder,
    pub label: String,
    pub depth: usize,
    pub collapsed: bool,
    pub lines: Option<LineStats>,
}

#[derive(Default)]
struct Directory<'a> {
    children: BTreeMap<&'a OsStr, Directory<'a>>,
    files: Vec<usize>,
    lines: Option<LineStats>,
}

#[derive(Clone, Default)]
pub(super) struct Layout {
    pub enabled: bool,
    pub collapsed: HashSet<Folder>,
}

impl Layout {
    pub fn append_files<'a>(
        &self,
        area: Option<Area>,
        files: impl Iterator<Item = (usize, &'a ChangedFile)>,
        count_svg_lines: bool,
        rows: &mut Vec<Row>,
    ) {
        let root_path = Folder::root(area);
        if self.collapsed.contains(&root_path) {
            return;
        }
        if !self.enabled {
            rows.extend(files.map(|(i, _)| Row::File(i, 0)));
            return;
        }
        let mut root = Directory::default();
        for (index, file) in files {
            let mut dir = &mut root;
            for component in file.path.parent().unwrap() {
                dir = dir.children.entry(component).or_default();
                if let Some(stats) = line_stats(file, count_svg_lines) {
                    let total = dir.lines.get_or_insert_default();
                    total.additions += stats.additions;
                    total.deletions += stats.deletions;
                }
            }
            dir.files.push(index);
        }
        self.flatten(root, &root_path, 0, rows);
    }

    fn flatten(&self, dir: Directory, parent: &Folder, depth: usize, rows: &mut Vec<Row>) {
        for (name, mut child) in dir.children {
            let mut label = PathBuf::from(name);
            while child.files.is_empty() && child.children.len() == 1 {
                let (name, next) = child.children.pop_first().unwrap();
                label.push(name);
                child = next;
            }
            let folder = Folder { area: parent.area, path: parent.path.join(&label) };
            let lines = child.lines;
            let collapsed = self.collapsed.contains(&folder);
            rows.push(Row::Folder(FolderRow {
                folder: folder.clone(),
                label: label.to_string_lossy().into_owned(),
                depth,
                collapsed,
                lines,
            }));
            if !collapsed {
                self.flatten(child, &folder, depth + 1, rows);
            }
        }
        rows.extend(dir.files.into_iter().map(|i| Row::File(i, depth)));
    }
}
