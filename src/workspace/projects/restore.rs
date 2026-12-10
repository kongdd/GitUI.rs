use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use gitui_rs::{session::Session, settings::Settings};
use gpui::{Context, Window};

use super::{
    PendingPage, Project, Workspace, Worktree,
    open::{load_project, open_local},
};

#[cfg(test)]
#[path = "../../../tests/workspace/restore.rs"]
mod tests;

pub(crate) struct Startup {
    pub(in crate::workspace) settings_path: Option<PathBuf>,
    pub(in crate::workspace) session_path: Option<PathBuf>,
    pub(in crate::workspace) settings: Settings,
    pub(in crate::workspace) error: Option<String>,
    pub(in crate::workspace) restored: async_channel::Receiver<RestoredProjects>,
}

impl Startup {
    pub(crate) fn start(paths: Vec<PathBuf>) -> Self {
        let (mut startup, work) = Self::prepare(paths, Settings::path(), Session::path());
        if let Err(error) = std::thread::Builder::new().name("gitui-restore".into()).spawn(work) {
            startup.error = Some(format!("Could not start session restore: {error}"));
        }
        startup
    }

    pub(in crate::workspace) fn prepare(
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

impl Workspace {
    pub(in crate::workspace) fn restore(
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
}

pub(in crate::workspace) struct RestoredProjects {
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
