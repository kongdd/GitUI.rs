use std::{
    collections::HashSet,
    path::{self, Path, PathBuf},
};

use anyhow::{Context as _, Result};
use gitui_rs::{
    git::{Repository, Status, ssh::SshClone},
    session::ProjectLocation,
    settings::Settings,
};
use gpui::{Context, PathPromptOptions, Window};

use super::{Catalog, PendingPage, ProjectTab, Workspace, Worktree};

impl Workspace {
    pub(in crate::workspace) fn choose_local(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_directory("Open Git Repository", window, cx, |this, path, _, _| {
            this.pending_paths.push(path);
        });
    }

    pub(in crate::workspace) fn choose_clone(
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
                this.open_project(None, window, cx, move |settings| {
                    load_project(source.into_parent(&parent)?, settings)
                });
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

    fn open_project(
        &mut self,
        warning: Option<String>,
        window: &Window,
        cx: &mut Context<Self>,
        load: impl FnOnce(&Settings) -> Result<Worktree> + Send + 'static,
    ) {
        let settings = self.settings.clone();
        self.run(
            window,
            cx,
            move || load(&settings),
            move |this, tree, window, cx| {
                let index = this.insert_tab(tree, window, cx);
                this.show_opened(index, window, cx);
                this.error = warning;
            },
        );
    }

    pub(in crate::workspace) fn open_added_worktree(
        &mut self,
        path: PathBuf,
        warning: Option<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.open_project(warning, window, cx, move |settings| {
            load_project(open_local(&path)?, settings)
        });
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

    pub(in crate::workspace) fn open_pending(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        if self.pending_paths.is_empty() {
            self.open_pending_ssh(window, cx);
            return;
        }
        let paths = std::mem::take(&mut self.pending_paths);
        if let Some((last, earlier)) = paths.split_last()
            && let Some(index) = self.local_tab_index(last)
            && earlier.iter().all(|path| self.local_tab_index(path).is_some())
        {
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
                    let location = (&tree.repo).into();
                    this.push_tab(location, PendingPage::Ready(Box::new(tree)));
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

    pub(in crate::workspace) fn local_tab_index(&self, path: &Path) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.local_path() == Some(path))
    }

    fn focus_open_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index == self.active && self.tabs[index].loaded().is_some() {
            self.refresh_active(cx);
        } else {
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
                if self.busy {
                    break;
                }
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
        let location = ProjectLocation::Ssh { ssh: address.parse().ok()? };
        self.tabs.iter().position(|tab| tab.location == location)
    }

    pub(in crate::workspace) fn open_resolved_ssh(
        &mut self,
        repo: Repository,
        status: Status,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) =
            self.repository_tab_index(&repo).filter(|&index| self.tabs[index].loaded().is_some())
        {
            self.focus_open_tab(index, window, cx);
        } else {
            self.open_project(None, window, cx, move |settings| {
                Ok(ssh_first_page(repo, status, settings))
            });
        }
    }
}

pub(super) fn open_local(path: &Path) -> Result<Repository> {
    Repository::open(path).with_context(|| format!("Could not open {}", path.display()))
}

fn ssh_first_page(repo: Repository, status: Status, settings: &Settings) -> Worktree {
    let catalog = Catalog::new(status, settings.history_filter(&repo));
    Worktree::from_catalog(repo, catalog)
}

pub(super) fn open_saved(location: &ProjectLocation, settings: &Settings) -> Result<Worktree> {
    match location {
        ProjectLocation::Local(path) => load_project(open_local(path)?, settings),
        ProjectLocation::Ssh { ssh } => {
            let (repo, status) =
                ssh.open_repository().with_context(|| format!("Could not reopen {ssh}"))?;
            Ok(ssh_first_page(repo, status, settings))
        }
    }
}

pub(super) fn load_project(repo: Repository, settings: &Settings) -> Result<Worktree> {
    let filter = settings.history_filter(&repo);
    let root = repo.root().to_owned();
    Catalog::load_initial(&repo, filter)
        .map(|catalog| Worktree::from_catalog(repo, catalog))
        .with_context(|| format!("Could not load {}", root.display()))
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
