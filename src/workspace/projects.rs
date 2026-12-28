mod open;
mod preload;
mod restore;

pub(crate) use restore::Startup;

use std::{collections::HashSet, path::Path, sync::Arc};

use anyhow::Result;
use futures_util::future::Shared;
use gitui_rs::{
    git::Repository,
    session::{ProjectLocation, Session},
    settings::Settings,
    ui::{repo_name, tab_after_close},
};
use gpui::{AppContext, Context, PromptLevel, ScrollHandle, Task, Window};
use gpui_component::input::TextareaState;

use super::{Catalog, FileList, Summary, Tab, Workspace, Worktree};

#[cfg(test)]
#[path = "../../tests/workspace/preload.rs"]
mod tests;

type Preload<T> = Shared<Task<Result<T, Arc<anyhow::Error>>>>;
pub(super) type HistoryPreload = Preload<Catalog>;

pub(super) struct ProjectTab {
    pub(super) id: u64,
    pub(super) history_preload: Option<HistoryPreload>,
    pub(super) location: ProjectLocation,
    project: Project,
}

enum Project {
    Pending(PendingPage),
    Loaded(Box<Tab>),
}

#[derive(Default)]
enum PendingPage {
    #[default]
    Empty,
    Loading(Preload<Worktree>),
    Ready(Box<Worktree>),
}

impl ProjectTab {
    fn load(
        &mut self,
        tree: Worktree,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        self.location = (&tree.repo).into();
        let tree_view = settings.tree_view(&tree.repo);
        let mut tab = Tab::new(tree, tree_view, window, cx);
        if tab.tree.repo.is_local() {
            tab.load_commit_files(cx);
        }
        self.project = Project::Loaded(Box::new(tab));
    }

    pub(super) fn loaded(&self) -> Option<&Tab> {
        match &self.project {
            Project::Pending(_) => None,
            Project::Loaded(tab) => Some(tab),
        }
    }

    pub(super) fn loaded_mut(&mut self) -> Option<&mut Tab> {
        match &mut self.project {
            Project::Pending(_) => None,
            Project::Loaded(tab) => Some(tab),
        }
    }

    pub(super) fn has_changes(&self) -> bool {
        match &self.project {
            Project::Pending(PendingPage::Ready(tree)) => tree.catalog.status.has_changes(),
            Project::Pending(_) => false,
            Project::Loaded(tab) => tab.tree.catalog.status.has_changes(),
        }
    }

    pub(super) fn local_path(&self) -> Option<&Path> {
        self.location.local_path()
    }
}

impl Workspace {
    pub(super) fn step_tab(&mut self, offset: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.active.checked_add_signed(offset) {
            self.switch_tab(index, window, cx);
        }
    }

    pub(super) fn switch_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.active == index && self.tab().is_some() {
            #[cfg(unix)]
            self.update_warm_hosts();
            return;
        }
        self.open_tab(index, window, cx);
    }

    fn open_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(index) else { return };
        if self.active != index {
            self.error = None;
        }
        if let Project::Pending(page) = &mut tab.project {
            if matches!(page, PendingPage::Ready(_)) {
                let PendingPage::Ready(tree) = std::mem::take(page) else { unreachable!() };
                tab.load(*tree, &self.settings, window, cx);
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
        load: Preload<Worktree>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.active;
        self.error = None;
        self.begin_busy(cx);
        self.activate_tab(index, window, cx);
        Self::finish_busy(window, cx, load, move |this, result, window, cx| match result {
            Ok(tree) => {
                this.tabs[index].load(tree, &this.settings, window, cx);
                this.show_opened(index, window, cx);
            }
            Err(error) => {
                if let Project::Pending(page) = &mut this.tabs[index].project {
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
        self.refresh_ci(cx);
        self.update_recent_host();
        #[cfg(unix)]
        self.update_warm_hosts();
        self.watch_active(cx);
        self.sync_status = None;
        self.update_title(window);
        self.tab_scroll.scroll_to_item(index);
        if self.tabs.is_empty() || !self.tab_focus.is_focused(window) {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn update_recent_host(&mut self) {
        if let Some(ssh) = self
            .tabs
            .get(self.active)
            .filter(|tab| tab.loaded().is_some())
            .and_then(|tab| tab.location.ssh_location())
        {
            self.last_ssh = Some(ssh.clone());
        } else if let Some(recent) = &self.last_ssh {
            self.last_ssh = self
                .tabs
                .iter()
                .filter_map(|tab| tab.location.ssh_location())
                .find(|ssh| ssh.same_host(recent))
                .cloned();
        }
    }

    #[cfg(unix)]
    fn update_warm_hosts(&mut self) {
        let open = self.tabs.iter().filter_map(|tab| tab.location.ssh_location());
        self.warm_hosts.retain(|host| open.clone().any(|ssh| host.maintains(ssh)));

        // Only the most recent host may be warmed before its first tab loads.
        let loaded = self.tabs.iter().filter_map(|tab| {
            tab.loaded()?;
            tab.location.ssh_location()
        });
        for ssh in loaded.chain(self.last_ssh.as_ref()) {
            if !self.warm_hosts.iter().any(|host| host.maintains(ssh))
                && let Ok(warm) = gitui_rs::git::ssh::WarmHost::start(ssh)
            {
                self.warm_hosts.push(warm);
            }
        }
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

    pub(super) fn remove_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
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

    fn show_opened(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_tab(index, window, cx);
        self.save_session(cx);
    }

    fn save_session(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.session_path.clone() else { return };
        let session = Session {
            projects: self.tabs.iter().map(|tab| tab.location.clone()).collect(),
            active: self.tabs.get(self.active).map(|tab| tab.location.clone()),
            last_ssh: self.last_ssh.clone(),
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
        let location = ProjectLocation::from(repo);
        self.tabs.iter().position(|tab| tab.location == location)
    }

    fn insert_tab(&mut self, tree: Worktree, window: &mut Window, cx: &mut Context<Self>) -> usize {
        let index = self
            .repository_tab_index(&tree.repo)
            .unwrap_or_else(|| self.push_tab((&tree.repo).into(), PendingPage::Empty));
        if self.tabs[index].loaded().is_none() {
            self.tabs[index].load(tree, &self.settings, window, cx);
        }
        index
    }

    fn push_tab(&mut self, location: ProjectLocation, page: PendingPage) -> usize {
        let index = self.tabs.len();
        self.tabs.push(ProjectTab {
            id: self.next_tab_id,
            history_preload: None,
            location,
            project: Project::Pending(page),
        });
        self.next_tab_id += 1;
        index
    }
}

impl Tab {
    fn new(
        tree: Worktree,
        tree_view: bool,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let message = cx
            .new(|cx| TextareaState::new(window, cx).placeholder("Commit Message").auto_grow(2, 5));
        cx.observe(&message, |_, _, cx| cx.notify()).detach();
        let summary = Summary::new(&tree);
        Self {
            provisional_page: tree.repo.is_local() || !tree.catalog.history_loaded,
            fresh_ssh_status: !tree.repo.is_local() && tree.catalog.status_pending,
            tree,
            ci: Default::default(),
            summary,
            files: FileList::new(tree_view),
            detail_scroll: ScrollHandle::new(),
            history_scroll: ScrollHandle::new(),
            preview_jobs: Default::default(),
            commit_files_job: None,
            message,
            ai_job: None,
            ai_edit: None,
            ai_error: None,
            ai_retry: None,
            comparison_error: None,
            refresh_error: None,
            refresh_error_dismissed: false,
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
