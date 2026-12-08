use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use gitui_rs::{
    git::{Repository, ssh::SshClone},
    session::Session,
    ui::{repo_name, tab_after_close},
};
use gpui::{AppContext, Context, EntityId, PathPromptOptions, PromptLevel, ScrollHandle, Window};
use gpui_component::input::TextareaState;

use super::{Summary, Tab, Workspace, Worktree};

impl Workspace {
    pub(super) fn restore(&mut self, paths: Vec<PathBuf>, window: &Window, cx: &mut Context<Self>) {
        let session_path = self.session_path.clone();
        self.run(
            window,
            cx,
            move || {
                let (saved, warning) = match session_path.as_deref().map(Session::load).transpose()
                {
                    Ok(saved) => (saved.unwrap_or_default(), None),
                    Err(error) => {
                        (Session::default(), Some(format!("Could not restore session: {error:#}")))
                    }
                };
                Ok((load_projects(saved.projects), saved.active, load_projects(paths), warning))
            },
            |this, (restored, active, added, warning), window, cx| {
                if warning.is_some() {
                    this.error = warning;
                }
                let last = this.insert_tabs(restored, window, cx);
                let restored = active.as_deref().and_then(|path| this.tab_index(path)).or(last);
                let added = this.insert_tabs(added, window, cx);
                this.activate_tab(added.or(restored).unwrap_or(0), window, cx);
                if added.is_some() {
                    this.save_session(cx);
                }
            },
        );
    }

    pub(super) fn switch_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.busy && index < self.tabs.len() && self.active != index {
            self.activate_tab(index, window, cx);
            self.save_session(cx);
        }
    }

    pub(super) fn move_tab(&mut self, source: EntityId, target: usize, cx: &mut Context<Self>) {
        if self.busy || target >= self.tabs.len() {
            return;
        }
        let Some(source) = self.tab_position(source).filter(|&index| index != target) else {
            return;
        };
        let active = self.tabs[self.active].message.entity_id();
        let tab = self.tabs.remove(source);
        self.tabs.insert(target, tab);
        self.active = self.tab_position(active).unwrap();
        self.save_session(cx);
        self.header.update(cx, |_, cx| cx.notify());
    }

    pub(super) fn tab_position(&self, id: EntityId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.message.entity_id() == id)
    }

    fn activate_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.removal.cancel();
        self.active = index;
        self.watch_active(cx);
        self.refresh_ci(cx);
        self.sync_status = None;
        self.update_title(window);
        self.tab_scroll.scroll_to_item(index);
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn update_title(&self, window: &mut Window) {
        let title = self.tree().map_or_else(
            || "GitUI".into(),
            |tree| format!("{} — GitUI", repo_name(tree.repo.root())),
        );
        window.set_window_title(&title);
    }

    pub(super) fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || index >= self.tabs.len() {
            return;
        }
        if self.tabs[index].message.read(cx).value().trim().is_empty() {
            self.remove_tab(index, window, cx);
            return;
        }
        self.begin_busy(cx);
        let answer = window.prompt(
            PromptLevel::Warning,
            "Discard commit draft?",
            None,
            &["Keep Tab", "Discard Draft"],
            cx,
        );
        Self::finish_busy(window, cx, answer, move |this, answer, window, cx| {
            if answer.ok() == Some(1) {
                this.remove_tab(index, window, cx);
            }
        });
    }

    fn remove_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.remove(index);
        self.activate_tab(tab_after_close(self.active, index, self.tabs.len()), window, cx);
        self.save_session(cx);
    }

    pub(super) fn choose_local(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_directory("Open Git Repository", window, cx, |this, path, _, _| {
            this.pending_paths.push(path);
        });
    }

    pub(super) fn choose_clone(
        &mut self,
        source: SshClone,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_directory(
            "Choose a folder for the clone",
            window,
            cx,
            move |this, parent, window, cx| {
                this.open_project(window, cx, move || source.into_parent(&parent));
            },
        );
    }

    fn choose_directory(
        &mut self,
        title: &str,
        window: &Window,
        cx: &mut Context<Self>,
        finish: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.begin_busy(cx);
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(title.into()),
        });
        Self::finish_busy(window, cx, prompt, |this, result, window, cx| match result {
            Ok(Ok(paths)) => {
                if let Some(path) = paths.into_iter().flatten().next() {
                    finish(this, path, window, cx);
                }
            }
            Ok(Err(error)) => this.error = Some(error.to_string()),
            Err(error) => this.error = Some(error.to_string()),
        });
    }

    pub(super) fn open_project(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        repository: impl FnOnce() -> Result<Repository> + Send + 'static,
    ) {
        self.run(
            window,
            cx,
            move || load_project(repository()?),
            |this, tree, window, cx| {
                let index = this.insert_tab(tree, window, cx);
                this.show_opened(index, window, cx);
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
                    this.show_opened(index, window, cx);
                }
            },
        );
    }

    fn show_opened(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_tab(index, window, cx);
        self.save_session(cx);
    }

    fn save_session(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.session_path.clone() else { return };
        let session = Session {
            projects: self.tabs.iter().filter_map(|tab| local_path(&tab.tree)).collect(),
            active: self.tree().and_then(local_path),
        };
        let pending = self.session_save.take();
        self.session_save = Some(cx.spawn(async move |workspace, cx| {
            if let Some(pending) = pending {
                pending.await;
            }
            if let Err(error) = cx.background_spawn(async move { session.save(&path) }).await {
                let _ = workspace.update(cx, |this, cx| {
                    this.error = Some(format!("Could not save session: {error:#}"));
                    cx.notify();
                });
            }
        }));
    }

    fn tab_index(&self, path: &Path) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.tree.repo.is_local() && tab.tree.repo.root() == path)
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
        if let Some(index) =
            self.tabs.iter().position(|tab| tab.tree.repo.same_location(&tree.repo))
        {
            return index;
        }
        let message = cx
            .new(|cx| TextareaState::new(window, cx).placeholder("Commit Message").auto_grow(2, 5));
        cx.observe(&message, |_, _, cx| cx.notify()).detach();
        let index = self.tabs.len();
        let summary = Summary::new(&tree);
        self.tabs.push(Tab {
            tree,
            ci: Default::default(),
            summary,
            detail_scroll: ScrollHandle::new(),
            preview_jobs: Default::default(),
            commit_stats_job: None,
            message,
            ai_job: None,
            ai_error: None,
            refresh_error: None,
            open_groups: HashSet::from(["Branches"]),
            split_diff: false,
            commit_selection: Default::default(),
        });
        index
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if let Some(save) = self.session_save.take() {
            save.detach();
        }
    }
}

fn local_path(tree: &Worktree) -> Option<PathBuf> {
    tree.repo.is_local().then(|| tree.repo.root().to_owned())
}

fn load_project(repo: Repository) -> Result<Worktree> {
    Worktree::load(repo, Default::default(), None)
}

fn load_projects(paths: Vec<PathBuf>) -> Vec<Result<Worktree>> {
    paths
        .into_iter()
        .map(|path| {
            Repository::open(&path)
                .and_then(load_project)
                .with_context(|| format!("Could not open {}", path.display()))
        })
        .collect()
}
