use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use gitui_rs::{git::Repository, session::Session};
use gpui::{AppContext, Context, ScrollHandle, Window};
use gpui_component::input::TextareaState;

use super::{Summary, Tab, Workspace, Worktree};

impl Workspace {
    pub(super) fn restore(&mut self, paths: Vec<PathBuf>, window: &Window, cx: &mut Context<Self>) {
        self.run(
            window,
            cx,
            move || {
                let (saved, warning) =
                    match Session::path().as_deref().map(Session::load).transpose() {
                        Ok(saved) => (saved.unwrap_or_default(), None),
                        Err(error) => (
                            Session::default(),
                            Some(format!("Could not restore session: {error:#}")),
                        ),
                    };
                Ok((
                    load_projects(saved.projects),
                    saved.active,
                    load_projects(paths),
                    warning,
                ))
            },
            |this, (restored, active, added, warning), window, cx| {
                if warning.is_some() {
                    this.error = warning;
                }
                let last = this.insert_tabs(restored, window, cx);
                let restored = active
                    .as_deref()
                    .and_then(|path| this.tab_index(path))
                    .or(last);
                let added = this.insert_tabs(added, window, cx);
                this.activate_tab(added.or(restored).unwrap_or(0), window, cx);
                if added.is_some() {
                    this.save_session();
                }
            },
        );
    }

    pub(crate) fn open(&mut self, paths: Vec<PathBuf>, window: &Window, cx: &mut Context<Self>) {
        self.pending_paths.extend(paths);
        self.open_pending(window, cx);
    }

    pub(super) fn open_pending(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.busy || self.pending_paths.is_empty() {
            return;
        }
        let paths = std::mem::take(&mut self.pending_paths);
        self.run(
            window,
            cx,
            move || Ok(load_projects(paths)),
            |this, results, window, cx| {
                if let Some(index) = this.insert_tabs(results, window, cx) {
                    this.activate_tab(index, window, cx);
                    this.save_session();
                }
            },
        );
    }

    pub(super) fn save_session(&mut self) {
        let Some(path) = Session::path() else { return };
        let session = Session {
            projects: self
                .tabs
                .iter()
                .map(|tab| tab.tree.repo.root().to_owned())
                .collect(),
            active: self.tree().map(|tree| tree.repo.root().to_owned()),
        };
        if let Err(error) = session.save(&path) {
            self.error = Some(format!("Could not save session: {error:#}"));
        }
    }

    fn tab_index(&self, path: &Path) -> Option<usize> {
        self.tabs
            .iter()
            .position(|tab| tab.tree.repo.root() == path)
    }

    fn insert_tabs(
        &mut self,
        results: Vec<Result<Worktree>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let mut last = None;
        for result in results {
            match result {
                Ok(tree) => last = Some(self.insert_tab(tree, window, cx)),
                Err(error) => self.error = Some(format!("{error:#}")),
            }
        }
        last
    }

    fn insert_tab(&mut self, tree: Worktree, window: &mut Window, cx: &mut Context<Self>) -> usize {
        if let Some(index) = self.tab_index(tree.repo.root()) {
            return index;
        }
        let message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Commit Message")
                .auto_grow(2, 5)
        });
        cx.observe(&message, |_, _, cx| cx.notify()).detach();
        let index = self.tabs.len();
        let summary = Summary::new(&tree);
        self.tabs.push(Tab {
            tree,
            summary,
            detail_scroll: ScrollHandle::new(),
            preview_jobs: Default::default(),
            message,
            open_groups: HashSet::from(["Branches"]),
            split_diffs: HashSet::new(),
        });
        index
    }
}

fn load_projects(paths: Vec<PathBuf>) -> Vec<Result<Worktree>> {
    paths
        .into_iter()
        .map(|path| {
            Repository::open(&path)
                .and_then(|repo| Worktree::load(repo, None))
                .with_context(|| format!("Could not open {}", path.display()))
        })
        .collect()
}
