use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsStr,
    path::PathBuf,
};

use gitui_rs::git::{Area, Change, ChangeGroup, ChangedFile, LineStats};

use super::Row;

#[derive(Clone, Eq, Hash, PartialEq)]
pub(super) struct Folder {
    pub area: Option<Area>,
    pub path: PathBuf,
}

impl Folder {
    pub fn root(area: Area) -> Self {
        Self { area: Some(area), path: PathBuf::new() }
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
    pub fn group_collapsed(&self, area: Area) -> bool {
        self.collapsed.contains(&Folder::root(area))
    }

    pub fn append(&self, group: &ChangeGroup, changes: &[Change], rows: &mut Vec<Row>) {
        if self.group_collapsed(group.area) {
            return;
        }
        let files = group.indices.iter().map(|&i| (i, &changes[i].file));
        self.append_files(Some(group.area), files, rows);
    }

    pub fn append_files<'a>(
        &self,
        area: Option<Area>,
        files: impl Iterator<Item = (usize, &'a ChangedFile)>,
        rows: &mut Vec<Row>,
    ) {
        if !self.enabled {
            rows.extend(files.map(|(i, _)| Row::File(i, 0)));
            return;
        }
        let mut root = Directory::default();
        for (index, file) in files {
            let mut dir = &mut root;
            for component in file.path.parent().unwrap() {
                dir = dir.children.entry(component).or_default();
                if let Some(stats) = file.stats {
                    let total = dir.lines.get_or_insert_default();
                    total.additions += stats.additions;
                    total.deletions += stats.deletions;
                }
            }
            dir.files.push(index);
        }
        let root_path = Folder { area, path: PathBuf::new() };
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
