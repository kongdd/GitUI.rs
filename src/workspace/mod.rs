mod ai;
mod catalog;
mod ci;
mod errors;
mod github;
mod history;
mod open_dialog;
mod preferences;
mod preview;
mod projects;
mod stage;
mod sync;
mod trash;
mod view;
mod watch;

pub(crate) use projects::Startup;

#[cfg(test)]
#[path = "../../tests/workspace/flows.rs"]
mod tests;

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result};
use gitui_rs::git::history::HistoryFilter;
use gitui_rs::git::{
    Area, Change, ChangedFile, CommitMode, DiscardPlan, LineStats, RemovalAction, Repository,
};
use gitui_rs::patch::Previews;
use gitui_rs::repository_app::RepositoryApp;
use gitui_rs::settings::Settings;
use gitui_rs::ui::{ChangeSelection, FileDirection, RemovalConfirmation, step_detail_file};
use gpui::{
    AppContext, Context, Entity, EntityId, FocusHandle, Image, ScrollHandle, SharedString, Task,
    Window, WindowHandle,
};
use gpui_component::input::TextareaState;

use catalog::Catalog;
use errors::{Command, ErrorPanel, Failure};
use history::CommitSelection;
use preview::{CachedPreview, FilePreview};
use projects::ProjectTab;
use stage::PendingStage;
pub use view::WorkspaceWindow;
pub(crate) use view::init_push_menu;
use view::{Summary, TabDrag, WorkspaceHeader};

pub struct Workspace {
    tabs: Vec<ProjectTab>,
    next_tab_id: u64,
    active: usize,
    watch: Option<Task<()>>,
    ci_job: Option<Task<()>>,
    tab_scroll: ScrollHandle,
    header: Entity<WorkspaceHeader>,
    tab_drag: Entity<TabDrag>,
    #[cfg(test)]
    render_count: usize,
    pending_paths: Vec<PathBuf>,
    pending_ssh: VecDeque<crate::open_request::SshRequest>,
    focus: FocusHandle,
    error_focus: FocusHandle,
    error_panel: Option<ErrorPanel>,
    removal: RemovalConfirmation<Update>,
    busy: bool,
    index_edit_files: Option<usize>,
    pending_stage: Option<PendingStage>,
    pushes: HashSet<PathBuf>,
    error: Option<String>,
    sync_status: Option<&'static str>,
    settings: Settings,
    settings_path: Option<PathBuf>,
    session_path: Option<PathBuf>,
    session_save: Option<Task<()>>,
    settings_dirty: bool,
    preferences: Option<WindowHandle<gpui_component::Root>>,
    opening_preferences: Option<Task<()>>,
    app_icons: RefCell<HashMap<String, Option<Arc<Image>>>>,
}

struct Tab {
    tree: Worktree,
    provisional_page: bool,
    ci: ci::CiBadges,
    summary: Summary,
    detail_scroll: ScrollHandle,
    history_scroll: ScrollHandle,
    preview_jobs: HashMap<usize, Task<()>>,
    commit_stats_job: Option<Task<()>>,
    message: Entity<TextareaState>,
    ai_job: Option<Task<()>>,
    ai_error: Option<String>,
    refresh_error: Option<String>,
    failures: VecDeque<Failure>,
    open_groups: HashSet<&'static str>,
    closed_remotes: HashSet<String>,
    split_diff: bool,
    commit_selection: CommitSelection,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Working,
    Commit(usize),
}

#[derive(Clone)]
struct Worktree {
    repo: Repository,
    catalog: Arc<Catalog>,
    page: Page,
    commit_files: Arc<[ChangedFile]>,
    previews: Previews<CachedPreview>,
    detail_file: Option<usize>,
}

struct HunkTarget {
    tab: EntityId,
    change: Change,
    patch: Arc<str>,
    header: String,
}

enum Update {
    Refresh,
    Discard(DiscardPlan),
    Delete(Vec<Change>),
    Commit(CommitMode, SharedString),
}

impl Worktree {
    fn load(repo: Repository, filter: HistoryFilter) -> Result<Self> {
        let catalog = Catalog::load(&repo, filter, None)?;
        let mut tree = Self::from_catalog(repo, catalog);
        if let Page::Commit(index) = tree.page {
            tree.commit_files = tree.repo.commit_files(&tree.catalog.commits[index])?.into();
        }
        Ok(tree)
    }

    fn from_catalog(repo: Repository, catalog: Catalog) -> Self {
        let page = catalog.initial_page();
        let files = match page {
            Page::Working => Vec::new(),
            Page::Commit(index) => catalog.commits[index].files.clone(),
        };
        Self::new(repo, Arc::new(catalog), page, files)
    }

    fn new(repo: Repository, catalog: Arc<Catalog>, page: Page, files: Vec<ChangedFile>) -> Self {
        Self {
            repo,
            catalog,
            page,
            commit_files: files.into(),
            previews: Previews::default(),
            detail_file: None,
        }
    }

    fn commit_totals(&self) -> Option<LineStats> {
        LineStats::total(self.commit_files.iter())
    }

    fn file_count(&self) -> usize {
        match self.page {
            Page::Working => self.catalog.status.changes.len(),
            Page::Commit(_) => self.commit_files.len(),
        }
    }

    fn file(&self, index: usize) -> (&ChangedFile, Option<&Change>) {
        match self.page {
            Page::Working => {
                let change = &self.catalog.status.changes[index];
                (&change.file, Some(change))
            }
            Page::Commit(_) => (&self.commit_files[index], None),
        }
    }

    fn review_editor_root(&self, change: Option<&Change>) -> Option<&Path> {
        let change = change?;
        // Only these diffs use the working file for their new-side line numbers.
        (self.repo.is_local()
            && matches!(change.area, Area::Working | Area::Untracked)
            && change.file.code != 'D')
            .then(|| self.repo.root())
    }

    fn preview_job(&self, index: usize) -> impl FnOnce() -> Result<FilePreview> + Send + 'static {
        let repo = self.repo.clone();
        let catalog = self.catalog.clone();
        let path = self.file(index).0.path.clone();
        let page = self.page;
        move || match page {
            Page::Working => FilePreview::working(&repo, &catalog.status.changes[index]),
            Page::Commit(commit) => {
                repo.commit_patch(&catalog.commits[commit], &path).map(FilePreview::Text)
            }
        }
    }
}

impl Workspace {
    pub fn new(startup: Startup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Startup { settings_path, session_path, settings, error, restored } = startup;
        window.set_window_title("GitUI");
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let owner = cx.entity();
        let mut workspace = Self {
            tabs: Vec::new(),
            next_tab_id: 0,
            active: 0,
            watch: None,
            ci_job: None,
            tab_scroll: ScrollHandle::new(),
            header: cx.new(|cx| WorkspaceHeader::new(&owner, cx)),
            tab_drag: cx.new(|_| TabDrag::new(owner.downgrade())),
            #[cfg(test)]
            render_count: 0,
            pending_paths: Vec::new(),
            pending_ssh: VecDeque::new(),
            focus,
            error_focus: cx.focus_handle(),
            error_panel: None,
            removal: RemovalConfirmation::default(),
            busy: false,
            index_edit_files: None,
            pending_stage: None,
            pushes: HashSet::new(),
            error,
            sync_status: None,
            settings,
            settings_path,
            session_path,
            session_save: None,
            settings_dirty: false,
            preferences: None,
            opening_preferences: None,
            app_icons: RefCell::default(),
        };
        cx.on_app_quit(|this, _| {
            let pending = this.session_save.take();
            async move {
                if let Some(pending) = pending {
                    pending.await;
                }
            }
        })
        .detach();
        workspace.restore(restored, window, cx);
        workspace
    }

    #[cfg(test)]
    fn with_paths(
        paths: Vec<PathBuf>,
        settings_path: Option<PathBuf>,
        session_path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (startup, work) = Startup::prepare(paths, settings_path, session_path);
        cx.background_executor().spawn(async move { work() }).detach();
        Self::new(startup, window, cx)
    }

    fn toggle_locations(&mut self, cx: &mut Context<Self>) {
        self.settings.show_locations = !self.settings.show_locations;
        self.settings_dirty = true;
        self.save_settings(cx);
        cx.notify();
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.settings_dirty) {
            return;
        }
        if let Some(path) = self.settings_path.as_deref()
            && let Err(error) = self.settings.save(path)
        {
            self.error = Some(format!("Could not save settings: {error:#}"));
            cx.notify();
        }
    }

    fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)?.loaded()
    }

    fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)?.loaded_mut()
    }

    fn tab_by_id(&mut self, id: EntityId) -> Option<&mut Tab> {
        self.tabs
            .iter_mut()
            .filter_map(ProjectTab::loaded_mut)
            .find(|tab| tab.message.entity_id() == id)
    }

    fn tree(&self) -> Option<&Worktree> {
        self.tab().map(|tab| &tab.tree)
    }

    fn navigate(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(tab) = self.tab_mut() else { return };
        tab.provisional_page = false;
        let tree = &tab.tree;
        if tree.page == page {
            return;
        }
        let files = match page {
            Page::Working => Vec::new(),
            Page::Commit(index) => tree.catalog.commits[index].files.clone(),
        };
        let tree = Worktree::new(tree.repo.clone(), tree.catalog.clone(), page, files);
        self.removal.cancel();
        self.focus.focus(window, cx);
        self.replace_tree(tree).load_commit_stats(cx);
        cx.notify();
    }

    fn toggle_remote(&mut self, remote: &str, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_mut() else { return };
        if !tab.closed_remotes.remove(remote) {
            tab.closed_remotes.insert(remote.to_owned());
        }
        cx.notify();
    }

    fn toggle_group(&mut self, group: &'static str, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_mut() else { return };
        if !tab.open_groups.remove(group) {
            tab.open_groups.insert(group);
        }
        cx.notify();
    }

    fn select_file(&mut self, index: usize, pin: Option<gpui::Pixels>, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_mut() else { return };
        tab.provisional_page = false;
        if let Some(top) = pin {
            tab.summary.align_file(index, top);
        }
        tab.tree.previews.toggle(index);
        tab.summary.remeasure_file(index);
        cx.notify();
    }

    fn show_detail_file(
        &mut self,
        file: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab_mut() else { return };
        tab.provisional_page = false;
        if let Some(index) = file {
            if !tab.tree.previews.is_expanded(index) {
                tab.tree.previews.expand(index);
                tab.summary.remeasure_file(index);
            }
            tab.detail_scroll.scroll_to_item(index);
        }
        tab.tree.detail_file = file;
        self.removal.cancel();
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn step_file(&mut self, direction: FileDirection, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tree) = self.tree() else { return };
        let file = step_detail_file(tree.detail_file, tree.file_count(), direction);
        if !self.busy && file != tree.detail_file {
            self.show_detail_file(file, window, cx);
        }
    }

    fn open_in_app(&mut self, app: RepositoryApp, window: &Window, cx: &mut Context<Self>) {
        let Some(tree) = self.tree() else { return };
        let repo = tree.repo.clone();
        self.run(window, cx, move || app.open(&repo), |_, (), _, _| {});
    }

    fn toggle_diff_layout(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_mut() else { return };
        tab.split_diff = !tab.split_diff;
        tab.summary.remeasure();
        cx.notify();
    }

    fn toggle_all_files(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_mut() else { return };
        tab.provisional_page = false;
        let count = tab.tree.file_count();
        tab.tree.previews.toggle_all(count);
        tab.summary.remeasure();
        cx.notify();
    }

    fn commit(&mut self, mode: CommitMode, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tab() else { return };
        let catalog = &tab.tree.catalog;
        let message = tab.message.read(cx).value();
        if catalog.allows_commit(mode, &message) {
            self.update(Update::Commit(mode, message), window, cx);
        }
    }

    fn update(&mut self, action: Update, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tree) = self.tree() else { return };
        if !tree.repo.is_local() && !matches!(action, Update::Refresh) {
            return;
        }
        let repo = tree.repo.clone();
        let filter = tree.catalog.filter.clone();
        let clear_message = matches!(action, Update::Commit(..));
        let force_ci = matches!(action, Update::Refresh);
        let command = match &action {
            Update::Refresh => "Refresh repository",
            Update::Discard(_) => "Discard changes",
            Update::Delete(_) => "Delete untracked files",
            Update::Commit(CommitMode::Normal, _) => "git commit",
            Update::Commit(CommitMode::Amend, _) => "git commit --amend",
            Update::Commit(CommitMode::NoVerify, _) => "git commit --no-verify",
            Update::Commit(CommitMode::AmendNoVerify, _) => "git commit --amend --no-verify",
        };
        self.replace(window, cx, command, clear_message, force_ci, move || {
            match action {
                Update::Refresh => {}
                Update::Discard(plan) => plan.apply(trash::put)?,
                Update::Delete(files) => repo.delete_untracked(&files, trash::put)?,
                Update::Commit(mode, message) => repo.commit_with_mode(mode, &message)?,
            }
            Worktree::load(repo, filter).context("Refresh failed; use ⌘R to reload.")
        });
    }

    fn press_removal(
        &mut self,
        selection: ChangeSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get(self.active).and_then(ProjectTab::loaded) else { return };
        if self.busy || !tab.tree.repo.is_local() || tab.tree.page != Page::Working {
            return;
        }
        if let Some(plan) = self.removal.take(selection) {
            self.update(plan, window, cx);
            return;
        }
        let Some((action, files)) = selection.removal(&tab.tree.catalog.status.changes) else {
            cx.notify();
            return;
        };
        match action {
            RemovalAction::Delete => {
                self.removal.arm(selection, Update::Delete(files));
                cx.notify();
            }
            RemovalAction::Discard => {
                let repo = tab.tree.repo.clone();
                let tab_id = tab.message.entity_id();
                self.run(
                    window,
                    cx,
                    move || Ok((repo.prepare_discard(&files)?, files)),
                    move |this, (plan, files), _, _| {
                        if this.tab().is_some_and(|tab| {
                            tab.message.entity_id() == tab_id
                                && tab.tree.page == Page::Working
                                && selection.files(&tab.tree.catalog.status.changes) == files
                        }) {
                            this.removal.complete(selection, Update::Discard(plan));
                        }
                    },
                );
                self.removal.prepare(selection);
            }
        }
    }

    fn replace_tree(&mut self, tree: Worktree) -> &mut Tab {
        let tab = self.tab_mut().unwrap();
        tab.replace_tree(tree);
        tab
    }

    fn replace(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        command: &'static str,
        clear_message: bool,
        force_ci: bool,
        work: impl FnOnce() -> Result<Worktree> + Send + 'static,
    ) {
        self.run_command(command, window, cx, work, move |this, tree, window, cx| {
            let refresh_ci = force_ci || this.ci_branch_changed(&tree.catalog);
            let tab = this.replace_tree(tree);
            tab.refresh_error = None;
            if clear_message {
                tab.message.update(cx, |message, cx| message.set_value("", window, cx));
            }
            if refresh_ci {
                this.start_ci_refresh(None, force_ci, cx);
            }
        });
    }

    fn confirm(
        title: &str,
        detail: &str,
        button: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        accept: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let answer =
            window.prompt(gpui::PromptLevel::Warning, title, Some(detail), &["Cancel", button], cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await.ok() == Some(1) {
                let _ = this.update_in(cx, accept);
            }
        })
        .detach();
    }

    fn begin_busy(&mut self, cx: &mut Context<Self>) {
        self.removal.cancel();
        self.busy = true;
        cx.notify();
    }

    fn finish_busy<T: 'static>(
        window: &Window,
        cx: &mut Context<Self>,
        wait: impl Future<Output = T> + 'static,
        finish: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result = wait.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                finish(this, result, window, cx);
                this.open_pending(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn run_command<T: Send + 'static>(
        &mut self,
        command: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        finish: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let tab = self.tab().unwrap().message.entity_id();
        self.run_result(window, cx, work, move |this, result, window, cx| match result {
            Ok(value) => finish(this, value, window, cx),
            Err(error) => this.command_failed(tab, Command::Other(command), error, window, cx),
        });
    }

    fn run<T: Send + 'static>(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        finish: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.run_result(window, cx, work, move |this, result, window, cx| match result {
            Ok(result) => finish(this, result, window, cx),
            Err(error) => this.error = Some(format!("{error:#}")),
        });
    }

    fn run_result<T: Send + 'static>(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        finish: impl FnOnce(&mut Self, Result<T>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy {
            return;
        }
        self.error = None;
        self.error_panel = None;
        self.sync_status = None;
        self.begin_busy(cx);
        let task = cx.background_executor().spawn(async move { work() });
        Self::finish_busy(window, cx, task, finish);
    }
}
