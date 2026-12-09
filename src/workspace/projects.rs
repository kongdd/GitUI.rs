use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result};
use futures_util::{FutureExt, future::Shared};
use gitui_rs::{
    git::{Repository, ssh::SshClone},
    session::Session,
    settings::Settings,
    ui::{repo_name, tab_after_close},
};
use gpui::{
    AppContext, AsyncApp, BackgroundExecutor, Context, PathPromptOptions, PromptLevel,
    ScrollHandle, Task, WeakEntity, Window,
};
use gpui_component::input::TextareaState;

use super::{Catalog, Summary, Tab, Workspace, Worktree};

#[cfg(test)]
#[path = "../../tests/workspace/preload.rs"]
mod tests;

pub(crate) struct Startup {
    pub(super) settings_path: Option<PathBuf>,
    pub(super) session_path: Option<PathBuf>,
    pub(super) settings: Settings,
    pub(super) error: Option<String>,
    pub(super) restored: async_channel::Receiver<RestoredProjects>,
}

impl Startup {
    pub(crate) fn start(paths: Vec<PathBuf>) -> Self {
        let (mut startup, work) = Self::prepare(paths, Settings::path(), Session::path());
        if let Err(error) = std::thread::Builder::new().name("gitui-restore".into()).spawn(work) {
            startup.error = Some(format!("Could not start session restore: {error}"));
        }
        startup
    }

    pub(super) fn prepare(
        paths: Vec<PathBuf>,
        settings_path: Option<PathBuf>,
        session_path: Option<PathBuf>,
    ) -> (Self, impl FnOnce() + Send + 'static) {
        let (settings, error) = match settings_path.as_deref().map(Settings::load).transpose() {
            Ok(settings) => (settings.unwrap_or_default(), None),
            Err(error) => {
                (Settings::default(), Some(format!("Could not load settings: {error:#}")))
            }
        };
        let (send, restored) = async_channel::bounded(1);
        let load_settings = settings.clone();
        let load_session = session_path.clone();
        let work = move || {
            let result = restore_projects(load_session.as_deref(), paths, &load_settings);
            let _ = send.try_send(result);
        };
        (Self { settings_path, session_path, settings, error, restored }, work)
    }
}

type Preload<T> = Shared<Task<Result<T, Arc<anyhow::Error>>>>;
pub(super) type HistoryPreload = Preload<Catalog>;

pub(super) struct ProjectTab {
    pub(super) id: u64,
    pub(super) history_preload: Option<HistoryPreload>,
    project: Project,
}

enum Project {
    Pending { path: PathBuf, page: PendingPage },
    Loaded(Box<Tab>),
}

#[derive(Default)]
enum PendingPage {
    #[default]
    Empty,
    Loading(Preload<(Repository, Catalog)>),
    Ready(Box<Worktree>),
}

fn preload<T: Clone + Send + 'static>(
    executor: &BackgroundExecutor,
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Preload<T> {
    executor.spawn(async move { work().map_err(Arc::new) }).shared()
}

impl Project {
    fn load(tree: Worktree, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let mut tab = Tab::new(tree, window, cx);
        if tab.tree.repo.is_local() {
            tab.load_commit_stats(cx);
        }
        Self::Loaded(Box::new(tab))
    }
}

impl ProjectTab {
    fn load_page(
        &mut self,
        settings: Settings,
        executor: &BackgroundExecutor,
    ) -> Option<Preload<(Repository, Catalog)>> {
        let Project::Pending { path, page } = &mut self.project else { return None };
        match page {
            PendingPage::Ready(_) => None,
            PendingPage::Loading(load) => Some(load.clone()),
            PendingPage::Empty => {
                let path = path.clone();
                let load =
                    preload(executor, move || load_local_catalog(open_local(&path)?, &settings));
                *page = PendingPage::Loading(load.clone());
                Some(load)
            }
        }
    }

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
            Project::Pending { page: PendingPage::Ready(tree), .. } => {
                tree.catalog.status.has_changes()
            }
            Project::Pending { .. } => false,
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
    pub(super) fn restore(
        &mut self,
        restored: async_channel::Receiver<RestoredProjects>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_busy(cx);
        Self::finish_busy(
            window,
            cx,
            async move { restored.recv().await },
            |this, result, window, cx| {
                let Ok(restored) = result else {
                    this.error.get_or_insert_with(|| "Could not restore session.".into());
                    return;
                };
                if let Some(warning) = restored.warning {
                    this.error = Some(warning);
                }
                for path in restored.paths {
                    this.push_tab(Project::Pending { path, page: PendingPage::Empty });
                }
                let mut active = 0;
                if let Some((index, tree)) = restored.loaded {
                    this.tabs[index].project = Project::load(tree, window, cx);
                    active = index;
                }
                this.activate_tab(active, window, cx);
                this.preload_tabs(0, cx);
                if restored.save {
                    this.save_session(cx);
                }
            },
        );
    }

    fn preload_tabs(&self, start: usize, cx: &mut Context<Self>) {
        let pending: Vec<_> = self.tabs[start..]
            .iter()
            .filter(|tab| tab.loaded().is_none())
            .map(|tab| tab.id)
            .collect();
        if pending.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            for &id in &pending {
                Self::preload_page(&this, cx, id).await?;
            }
            // Prepare every first page before walking any inactive repository's history.
            for id in pending {
                Self::preload_history(&this, cx, id).await?;
            }
            Ok::<(), anyhow::Error>(())
        })
        .detach();
    }

    fn project_tab_mut(&mut self, id: u64) -> Option<&mut ProjectTab> {
        let index = self.tab_position(id)?;
        self.tabs.get_mut(index)
    }

    async fn preload_page(this: &WeakEntity<Self>, cx: &mut AsyncApp, id: u64) -> Result<()> {
        let load = this.update(cx, |this, cx| {
            let settings = this.settings.clone();
            this.project_tab_mut(id)?.load_page(settings, cx.background_executor())
        })?;
        let Some(load) = load else { return Ok(()) };
        let result = load.clone().await;
        this.update(cx, |this, cx| {
            if this.busy && this.tabs.get(this.active).is_some_and(|tab| tab.id == id) {
                return; // The waiting click owns the result.
            }
            let Some(tab) = this.project_tab_mut(id) else { return };
            if let Project::Pending { page, .. } = &mut tab.project
                && let PendingPage::Loading(current) = page
                && current.ptr_eq(&load)
            {
                *page = result.map_or(PendingPage::Empty, |(repo, catalog)| {
                    PendingPage::Ready(Box::new(Worktree::from_catalog(repo, catalog)))
                });
                this.header.update(cx, |_, cx| cx.notify());
            }
        })
    }

    async fn preload_history(this: &WeakEntity<Self>, cx: &mut AsyncApp, id: u64) -> Result<()> {
        let load = this.update(cx, |this, cx| {
            let tab = this.project_tab_mut(id)?;
            let Project::Pending { page: PendingPage::Ready(tree), .. } = &tab.project else {
                return None;
            };
            let repo = tree.repo.clone();
            let filter = tree.catalog.filter.clone();
            let load = preload(cx.background_executor(), move || {
                Catalog::load_with_status(&repo, filter, None, Repository::status_paths)
            });
            tab.history_preload = Some(load.clone());
            Some(load)
        })?;
        let Some(load) = load else { return Ok(()) };
        let result = load.await;
        this.update(cx, |this, cx| {
            let Some(tab) = this.project_tab_mut(id) else { return };
            if let Project::Pending { page: PendingPage::Ready(tree), .. } = &mut tab.project {
                tab.history_preload = None;
                if let Ok(catalog) = result {
                    let changed = tree.catalog.status.has_changes() != catalog.status.has_changes();
                    **tree = Worktree::from_catalog(tree.repo.clone(), catalog);
                    if changed {
                        this.header.update(cx, |_, cx| cx.notify());
                    }
                }
            }
        })
    }

    pub(super) fn switch_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || (self.active == index && self.tab().is_some()) {
            return;
        }
        self.open_tab(index, window, cx);
    }

    fn open_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(index) else { return };
        if self.active != index {
            self.error = None;
        }
        if let Project::Pending { page, .. } = &mut tab.project {
            if matches!(page, PendingPage::Ready(_)) {
                let PendingPage::Ready(tree) = std::mem::take(page) else { unreachable!() };
                tab.project = Project::load(*tree, window, cx);
            } else if let Some(load) =
                tab.load_page(self.settings.clone(), cx.background_executor())
            {
                self.load_tab(index, load, window, cx);
                return;
            }
        }
        self.show_opened(index, window, cx);
    }

    fn load_tab(
        &mut self,
        index: usize,
        load: Preload<(Repository, Catalog)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.active;
        self.error = None;
        self.begin_busy(cx);
        self.activate_tab(index, window, cx);
        Self::finish_busy(window, cx, load, move |this, result, window, cx| match result {
            Ok((repo, catalog)) => {
                let tree = Worktree::from_catalog(repo, catalog);
                this.tabs[index].project = Project::load(tree, window, cx);
                this.show_opened(index, window, cx);
            }
            Err(error) => {
                if let Project::Pending { page, .. } = &mut this.tabs[index].project {
                    *page = PendingPage::Empty;
                }
                this.activate_tab(previous, window, cx);
                this.error = Some(format!("{error:#}"));
            }
        });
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
        self.error_panel = None;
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
        if self.active == index {
            self.error = None;
        }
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
        let known =
            self.tabs.iter().filter_map(ProjectTab::local_path).map(Path::to_owned).collect();
        let settings = self.settings.clone();
        self.run(
            window,
            cx,
            move || Ok(load_projects(paths, known, &settings)),
            |this, opened, window, cx| {
                let start = this.tabs.len();
                for tree in opened.added {
                    let path = tree.repo.root().to_owned();
                    let page = PendingPage::Ready(Box::new(tree));
                    this.push_tab(Project::Pending { path, page });
                }
                if let Some(path) = opened.selected
                    && let Some(index) =
                        this.tabs.iter().position(|tab| tab.local_path() == Some(&path))
                {
                    this.open_tab(index, window, cx);
                }
                if let Some(warning) = opened.warning {
                    this.error = Some(warning);
                }
                this.preload_tabs(start, cx);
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
        self.tabs.push(ProjectTab { id: self.next_tab_id, history_preload: None, project });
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
            provisional_page: tree.repo.is_local(),
            tree,
            ci: Default::default(),
            summary,
            detail_scroll: ScrollHandle::new(),
            history_scroll: ScrollHandle::new(),
            preview_jobs: Default::default(),
            commit_stats_job: None,
            message,
            ai_job: None,
            ai_error: None,
            refresh_error: None,
            failures: Default::default(),
            open_groups: HashSet::from(["Branches", "Remotes", "Tags"]),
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

pub(super) struct RestoredProjects {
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

fn load_local_catalog(repo: Repository, settings: &Settings) -> Result<(Repository, Catalog)> {
    let catalog = Catalog::load_initial(&repo, settings.history_filter(&repo))
        .with_context(|| format!("Could not load {}", repo.root().display()))?;
    Ok((repo, catalog))
}

fn load_project(repo: Repository, settings: &Settings) -> Result<Worktree> {
    if repo.is_local() {
        let (repo, catalog) = load_local_catalog(repo, settings)?;
        return Ok(Worktree::from_catalog(repo, catalog));
    }
    let filter = settings.history_filter(&repo);
    let root = repo.root().to_owned();
    Worktree::load(repo, filter).with_context(|| format!("Could not load {}", root.display()))
}

#[derive(Default)]
struct OpenedProjects {
    added: Vec<Worktree>,
    selected: Option<PathBuf>,
    warning: Option<String>,
}

fn load_projects(
    paths: Vec<PathBuf>,
    mut known: HashSet<PathBuf>,
    settings: &Settings,
) -> OpenedProjects {
    let mut opened = OpenedProjects::default();
    for path in paths {
        let result = open_local(&path).and_then(|repo| {
            let root = repo.root().to_owned();
            if !known.contains(&root) {
                opened.added.push(load_project(repo, settings)?);
                known.insert(root.clone());
            }
            Ok(root)
        });
        match result {
            Ok(root) => opened.selected = Some(root),
            Err(error) => opened.warning = Some(format!("{error:#}")),
        }
    }
    opened
}
