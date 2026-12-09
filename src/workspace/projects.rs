use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use gitui_rs::{
    git::{Repository, ssh::SshClone},
    session::Session,
    settings::Settings,
    ui::{repo_name, tab_after_close},
};
use gpui::{AppContext, Context, PathPromptOptions, PromptLevel, ScrollHandle, Window};
use gpui_component::input::TextareaState;

use super::{Summary, Tab, Workspace, Worktree};

pub(super) struct ProjectTab {
    pub(super) id: u64,
    project: Project,
}

enum Project {
    Pending { path: PathBuf, dirty: bool },
    Loaded(Box<Tab>),
}

impl Project {
    fn load(tree: Worktree, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        Self::Loaded(Box::new(Tab::new(tree, window, cx)))
    }
}

impl ProjectTab {
    pub(super) fn loaded(&self) -> Option<&Tab> {
        match &self.project {
            Project::Pending { .. } => None,
            Project::Loaded(tab) => Some(tab),
        }
    }

    pub(super) fn loaded_mut(&mut self) -> Option<&mut Tab> {
        match &mut self.project {
            Project::Pending { .. } => None,
            Project::Loaded(tab) => Some(tab),
        }
    }

    pub(super) fn has_changes(&self) -> bool {
        match &self.project {
            Project::Pending { dirty, .. } => *dirty,
            Project::Loaded(tab) => tab.tree.catalog.status.has_changes(),
        }
    }

    pub(super) fn local_path(&self) -> Option<&Path> {
        match &self.project {
            Project::Pending { path, .. } => Some(path),
            Project::Loaded(tab) => tab.tree.repo.is_local().then(|| tab.tree.repo.root()),
        }
    }
}

impl Workspace {
    pub(super) fn restore(&mut self, paths: Vec<PathBuf>, window: &Window, cx: &mut Context<Self>) {
        let session_path = self.session_path.clone();
        let settings = self.settings.clone();
        self.run(
            window,
            cx,
            move || Ok(restore_projects(session_path.as_deref(), paths, &settings)),
            |this, restored, window, cx| {
                this.error = restored.warning;
                for path in restored.paths {
                    this.push_tab(Project::Pending { path, dirty: false });
                }
                let mut active = 0;
                if let Some((index, tree)) = restored.loaded {
                    this.tabs[index].project = Project::load(tree, window, cx);
                    active = index;
                }
                this.activate_tab(active, window, cx);
                this.check_pending_tabs(cx);
                if restored.save {
                    this.save_session(cx);
                }
            },
        );
    }

    fn check_pending_tabs(&self, cx: &mut Context<Self>) {
        let pending: Vec<_> = self
            .tabs
            .iter()
            .filter_map(|tab| match &tab.project {
                Project::Pending { path, .. } => Some((tab.id, path.clone())),
                Project::Loaded(_) => None,
            })
            .collect();
        cx.spawn(async move |this, cx| {
            for (id, path) in pending {
                let has_changes = cx
                    .background_spawn(async move {
                        open_local(&path).and_then(|repo| repo.has_changes()).unwrap_or(false)
                    })
                    .await;
                if this
                    .update(cx, |this, cx| {
                        if has_changes
                            && let Some(index) = this.tab_position(id)
                            && let Project::Pending { dirty, .. } = &mut this.tabs[index].project
                        {
                            *dirty = true;
                            this.header.update(cx, |_, cx| cx.notify());
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn switch_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || (self.active == index && self.tab().is_some()) {
            return;
        }
        match self.tabs.get(index).map(|tab| &tab.project) {
            Some(Project::Loaded(_)) => self.show_opened(index, window, cx),
            Some(Project::Pending { path, .. }) => {
                let path = path.clone();
                let settings = self.settings.clone();
                self.run(
                    window,
                    cx,
                    move || load_local_project(&path, &settings),
                    move |this, tree, window, cx| {
                        this.tabs[index].project = Project::load(tree, window, cx);
                        this.show_opened(index, window, cx);
                    },
                );
            }
            None => {}
        }
    }

    pub(super) fn move_tab(&mut self, source: u64, target: usize, cx: &mut Context<Self>) {
        if self.busy || target >= self.tabs.len() {
            return;
        }
        let Some(source) = self.tab_position(source).filter(|&index| index != target) else {
            return;
        };
        let active = self.tabs[self.active].id;
        let tab = self.tabs.remove(source);
        self.tabs.insert(target, tab);
        self.active = self.tab_position(active).unwrap();
        self.save_session(cx);
        self.header.update(cx, |_, cx| cx.notify());
    }

    pub(super) fn tab_position(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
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
        if self.tabs[index]
            .loaded()
            .is_none_or(|tab| tab.message.read(cx).value().trim().is_empty())
        {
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
        let active = tab_after_close(self.active, index, self.tabs.len());
        self.activate_tab(active, window, cx);
        self.save_session(cx);
        if self.tab().is_none() {
            self.switch_tab(active, window, cx);
        }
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
        let settings = self.settings.clone();
        self.run(
            window,
            cx,
            move || load_project(repository()?, &settings),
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
        let settings = self.settings.clone();
        self.run(
            window,
            cx,
            move || Ok(load_projects(paths, &settings)),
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
            projects: self
                .tabs
                .iter()
                .filter_map(|tab| tab.local_path().map(Path::to_owned))
                .collect(),
            active: self.tabs.get(self.active).and_then(ProjectTab::local_path).map(Path::to_owned),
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
        let index = self.tabs.iter().position(|tab| match &tab.project {
            Project::Pending { path, .. } => tree.repo.is_local() && tree.repo.root() == path,
            Project::Loaded(tab) => tab.tree.repo.same_location(&tree.repo),
        });
        if let Some(index) = index {
            if self.tabs[index].loaded().is_none() {
                self.tabs[index].project = Project::load(tree, window, cx);
            }
            return index;
        }
        self.push_tab(Project::load(tree, window, cx))
    }

    fn push_tab(&mut self, project: Project) -> usize {
        let index = self.tabs.len();
        self.tabs.push(ProjectTab { id: self.next_tab_id, project });
        self.next_tab_id += 1;
        index
    }
}

impl Tab {
    fn new(tree: Worktree, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let message = cx
            .new(|cx| TextareaState::new(window, cx).placeholder("Commit Message").auto_grow(2, 5));
        cx.observe(&message, |_, _, cx| cx.notify()).detach();
        let summary = Summary::new(&tree);
        Self {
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
            open_groups: HashSet::from(["Branches", "Remotes"]),
            closed_remotes: HashSet::new(),
            split_diff: false,
            commit_selection: Default::default(),
        }
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if let Some(save) = self.session_save.take() {
            save.detach();
        }
    }
}

struct RestoredProjects {
    paths: Vec<PathBuf>,
    loaded: Option<(usize, Worktree)>,
    warning: Option<String>,
    save: bool,
}

fn restore_projects(
    session_path: Option<&Path>,
    requested: Vec<PathBuf>,
    settings: &Settings,
) -> RestoredProjects {
    let (saved, mut warning) = match session_path.map(Session::load).transpose() {
        Ok(saved) => (saved.unwrap_or_default(), None),
        Err(error) => (Session::default(), Some(format!("Could not restore session: {error:#}"))),
    };
    let mut paths = saved.projects;
    let mut unique = HashSet::new();
    paths.retain(|path| unique.insert(path.clone()));
    let saved_active =
        saved.active.and_then(|active| paths.iter().position(|path| *path == active));
    let mut preferred = Vec::new();
    for path in requested {
        match open_local(&path) {
            Ok(repo) => {
                let index =
                    paths.iter().position(|path| path == repo.root()).unwrap_or_else(|| {
                        paths.push(repo.root().to_owned());
                        paths.len() - 1
                    });
                preferred.push((index, repo));
            }
            Err(error) => warning = Some(format!("{error:#}")),
        }
    }
    let added = !preferred.is_empty();
    let mut tried = HashSet::new();
    // Stop at the first usable tab; the rest keep only their saved paths.
    let fallback = saved_active.into_iter().chain((0..paths.len()).rev());
    let loaded = preferred
        .into_iter()
        .rev()
        .map(|(index, repo)| (index, Some(repo)))
        .chain(fallback.map(|index| (index, None)))
        .filter(|(index, _)| tried.insert(*index))
        .find_map(|(index, repo)| {
            let result = repo
                .map_or_else(|| open_local(&paths[index]), Ok)
                .and_then(|repo| load_project(repo, settings));
            match result {
                Ok(tree) => Some((index, tree)),
                Err(error) => {
                    warning = Some(format!("{error:#}"));
                    None
                }
            }
        });
    let save = added || loaded.as_ref().is_some_and(|(index, _)| Some(*index) != saved_active);
    RestoredProjects { paths, loaded, warning, save }
}

fn open_local(path: &Path) -> Result<Repository> {
    Repository::open(path).with_context(|| format!("Could not open {}", path.display()))
}

fn load_project(repo: Repository, settings: &Settings) -> Result<Worktree> {
    let filter = settings.history_filter(&repo);
    let root = repo.root().to_owned();
    Worktree::load(repo, filter, None).with_context(|| format!("Could not load {}", root.display()))
}

fn load_local_project(path: &Path, settings: &Settings) -> Result<Worktree> {
    load_project(open_local(path)?, settings)
}

fn load_projects(paths: Vec<PathBuf>, settings: &Settings) -> Vec<Result<Worktree>> {
    paths.into_iter().map(|path| load_local_project(&path, settings)).collect()
}
