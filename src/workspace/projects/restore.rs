use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use gitui_rs::{
    session::{ProjectLocation, Session},
    settings::Settings,
};
use gpui::{Context, Window};

use super::{
    PendingPage, Workspace, Worktree,
    open::{load_project, open_local, open_saved},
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
            let result =
                restore_projects(load_session.as_deref(), paths, &load_settings, open_saved);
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
                for location in restored.locations {
                    this.push_tab(location, PendingPage::Empty);
                }
                if let Some(tree) = restored.loaded {
                    this.tabs[restored.active].load(tree, &this.settings, window, cx);
                }
                this.last_ssh = restored.last_ssh;
                this.activate_tab(restored.active, window, cx);
                this.preload_tabs(0, cx);
                if restored.save {
                    this.save_session(cx);
                }
            },
        );
    }
}

pub(in crate::workspace) struct RestoredProjects {
    locations: Vec<ProjectLocation>,
    last_ssh: Option<gitui_rs::git::ssh::SshLocation>,
    active: usize,
    loaded: Option<Worktree>,
    warning: Option<String>,
    save: bool,
}

fn restore_projects(
    session_path: Option<&Path>,
    requested: Vec<PathBuf>,
    settings: &Settings,
    open: impl Fn(&ProjectLocation, &Settings) -> anyhow::Result<Worktree>,
) -> RestoredProjects {
    let (saved, mut warning) = match session_path.map(Session::load).transpose() {
        Ok(saved) => (saved.unwrap_or_default(), None),
        Err(error) => (Session::default(), Some(format!("Could not restore session: {error:#}"))),
    };
    let last_ssh = saved.ssh_to_warm().cloned();
    let mut locations = saved.projects;
    let mut unique = HashSet::new();
    locations.retain(|location| unique.insert(location.clone()));
    let saved_active =
        saved.active.and_then(|active| locations.iter().position(|location| *location == active));
    let mut preferred = Vec::new();
    for path in requested {
        match open_local(&path) {
            Ok(repo) => {
                let location = ProjectLocation::from(&repo);
                let index = locations.iter().position(|l| *l == location).unwrap_or_else(|| {
                    locations.push(location);
                    locations.len() - 1
                });
                preferred.push((index, repo));
            }
            Err(error) => warning = Some(format!("{error:#}")),
        }
    }
    let added = !preferred.is_empty();
    let mut tried = HashSet::new();
    // Only the saved active SSH tab reconnects at startup.
    let local_fallback = locations
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(index, location)| location.local_path().map(|_| index));
    let fallback = saved_active.into_iter().chain(local_fallback);
    let loaded = preferred
        .into_iter()
        .rev()
        .map(|(index, repo)| (index, Some(repo)))
        .chain(fallback.map(|index| (index, None)))
        .filter(|(index, _)| tried.insert(*index))
        .find_map(|(index, repo)| {
            let result = repo.map_or_else(
                || open(&locations[index], settings),
                |repo| load_project(repo, settings),
            );
            match result {
                Ok(tree) => Some((index, tree)),
                Err(error) => {
                    warning = Some(format!("{error:#}"));
                    None
                }
            }
        });
    let loaded_index = loaded.as_ref().map(|(index, _)| *index);
    let active = loaded_index.or(saved_active).unwrap_or(0);
    let save = added || loaded_index.is_some_and(|index| Some(index) != saved_active);
    RestoredProjects {
        locations,
        last_ssh,
        active,
        loaded: loaded.map(|(_, tree)| tree),
        warning,
        save,
    }
}
