mod preload;
mod restore;

pub(crate) use restore::Startup;

use std::{
    collections::HashSet,
    path::{self, Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result};
use futures_util::future::Shared;
use gitui_rs::{
    git::{
        Repository,
        ssh::{SshClone, SshLocation},
    },
    session::Session,
    settings::Settings,
    ui::{repo_name, tab_after_close},
};
use gpui::{AppContext, Context, PathPromptOptions, PromptLevel, ScrollHandle, Task, Window};
use gpui_component::input::TextareaState;

use super::{Catalog, Summary, Tab, Workspace, Worktree};

#[cfg(test)]
#[path = "../../tests/workspace/preload.rs"]
mod tests;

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

    pub(crate) fn open(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_paths
            .extend(paths.into_iter().map(|path| path::absolute(&path).unwrap_or(path)));
        self.open_pending(window, cx);
    }

    pub(crate) fn open_ssh_urls(
        &mut self,
        requests: Vec<crate::open_request::SshRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_ssh.extend(requests);
        self.open_pending(window, cx);
    }

    pub(super) fn open_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.pending_paths.is_empty() {
            self.open_pending_ssh(window, cx);
            return;
        }
        let paths = std::mem::take(&mut self.pending_paths);
        if let Some(index) = self.last_open_local_tab(&paths) {
            self.focus_open_tab(index, window, cx);
            if !self.busy {
                self.open_pending_ssh(window, cx);
            }
            return;
        }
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
                    && let Some(index) = this.local_tab_index(&path)
                {
                    this.focus_open_tab(index, window, cx);
                }
                if let Some(warning) = opened.warning {
                    this.error = Some(warning);
                }
                this.preload_tabs(start, cx);
            },
        );
    }

    fn last_open_local_tab(&self, paths: &[PathBuf]) -> Option<usize> {
        let (last, earlier) = paths.split_last()?;
        if earlier.iter().all(|path| self.local_tab_index(path).is_some()) {
            self.local_tab_index(last)
        } else {
            None
        }
    }

    fn local_tab_index(&self, path: &Path) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.local_path() == Some(path))
    }

    fn focus_open_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index != self.active || self.tabs[index].loaded().is_none() {
            self.open_tab(index, window, cx);
        }
    }

    fn open_pending_ssh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::open_request::SshRequest;

        while let Some(request) = self.pending_ssh.pop_front() {
            let (address, confirm) = match request {
                SshRequest::Direct(address) => (address, false),
                SshRequest::Confirm(address) => (address, true),
            };
            if let Some(index) = self.ssh_tab_index(&address) {
                self.focus_open_tab(index, window, cx);
                continue;
            }
            if confirm {
                self.confirm_ssh(address, window, cx);
            } else {
                self.open_ssh(address, window, cx);
            }
            break;
        }
    }

    fn ssh_tab_index(&self, address: &str) -> Option<usize> {
        let location: SshLocation = address.parse().ok()?;
        self.tabs.iter().position(|tab| {
            tab.loaded().is_some_and(|tab| location.matches_repository(&tab.tree.repo))
        })
    }

    pub(super) fn open_resolved_ssh(
        &mut self,
        repo: Repository,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.repository_tab_index(&repo) {
            self.focus_open_tab(index, window, cx);
        } else {
            self.open_project(window, cx, move || Ok(repo));
        }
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

    fn repository_tab_index(&self, repo: &Repository) -> Option<usize> {
        self.tabs.iter().position(|tab| match &tab.project {
            Project::Pending { path, .. } => repo.is_local() && repo.root() == path,
            Project::Loaded(tab) => tab.tree.repo.same_location(repo),
        })
    }

    fn insert_tab(&mut self, tree: Worktree, window: &mut Window, cx: &mut Context<Self>) -> usize {
        if let Some(index) = self.repository_tab_index(&tree.repo) {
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
        let root = known
            .get(&path)
            .cloned()
            .or_else(|| path.canonicalize().ok().filter(|absolute| known.contains(absolute)));
        if let Some(root) = root {
            opened.selected = Some(root);
            continue;
        }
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
