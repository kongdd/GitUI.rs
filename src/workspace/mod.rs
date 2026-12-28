mod ai;
mod catalog;
mod ci;
mod errors;
mod github;
mod history;
mod linked_worktrees;
mod open_dialog;
mod palette;
mod preferences;
mod preview;
mod projects;
mod stage;
mod sync;
mod trash;
mod view;
mod watch;
mod worktree;

pub(crate) use projects::Startup;

#[cfg(test)]
#[path = "../../tests/workspace/removal.rs"]
mod removal_tests;
#[cfg(test)]
#[path = "../../tests/workspace/flows.rs"]
mod tests;

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
};

use anyhow::{Context as _, Result};
use gitui_rs::git::{Change, CommitMode, RemovalAction, RemovalPlan, Repository};
use gitui_rs::repository_app::RepositoryApp;
use gitui_rs::session::ProjectLocation;
use gitui_rs::settings::Settings;
use gitui_rs::ui::{ChangeSelection, FileDirection, RemovalConfirmation, step_detail_file};
use gpui::{
    AppContext, Context, Entity, EntityId, FocusHandle, Image, Modifiers, ScrollHandle,
    SharedString, Task, Window, WindowHandle,
};
use gpui_component::input::TextareaState;
use gpui_interactions::SelectionChange;

use catalog::Catalog;
use errors::{Command, ErrorPanel, Failure};
use history::CommitSelection;
use preview::FilePreview;
use projects::ProjectTab;
use stage::PendingStage;
pub use view::WorkspaceWindow;
pub(crate) use view::init_push_menu;
use view::{FileList, Summary, TabDrag, WorkspaceHeader};
use worktree::{Page, Worktree};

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
    tab_focus: FocusHandle,
    files_focus: FocusHandle,
    error_focus: FocusHandle,
    error_panel: Option<ErrorPanel>,
    removal: RemovalConfirmation<(RemovalAction, RemovalPlan)>,
    busy: bool,
    index_edit_files: Option<usize>,
    pending_stage: Option<PendingStage>,
    pushes: HashSet<ProjectLocation>,
    error: Option<String>,
    sync_status: Option<&'static str>,
    settings: Settings,
    settings_path: Option<PathBuf>,
    session_path: Option<PathBuf>,
    session_save: Option<Task<()>>,
    last_ssh: Option<gitui_rs::git::ssh::SshLocation>,
    #[cfg(unix)]
    warm_hosts: Vec<Arc<gitui_rs::git::ssh::WarmHost>>,
    settings_dirty: bool,
    rewrite_approved: Option<String>,
    preferences: Option<WindowHandle<gpui_component::Root>>,
    opening_preferences: Option<Task<()>>,
    app_icons: RefCell<HashMap<String, Option<Arc<Image>>>>,
}

struct Tab {
    tree: Worktree,
    provisional_page: bool,
    fresh_ssh_status: bool,
    ci: ci::CiBadges,
    summary: Summary,
    files: FileList,
    detail_scroll: ScrollHandle,
    history_scroll: ScrollHandle,
    preview_jobs: HashMap<usize, Task<()>>,
    commit_files_job: Option<Task<()>>,
    message: Entity<TextareaState>,
    ai_job: Option<ai::AiJob>,
    ai_edit: Option<ai::DraftEdit>,
    ai_error: Option<String>,
    ai_retry: Option<ai::DraftAction>,
    comparison_error: Option<String>,
    refresh_error: Option<String>,
    refresh_error_dismissed: bool,
    failures: VecDeque<Failure>,
    open_groups: HashSet<&'static str>,
    closed_remotes: HashSet<String>,
    split_diff: bool,
    commit_selection: CommitSelection,
}

struct HunkTarget {
    tab: EntityId,
    change: Change,
    patch: Arc<str>,
    header: String,
}

enum Update {
    Refresh,
    Commit(CommitMode, SharedString),
}

impl Tab {
    fn open_page(&mut self, page: Page, cx: &mut Context<Workspace>) {
        let tree = Worktree::for_page(self.tree.repo.clone(), self.tree.catalog.clone(), page);
        self.replace_tree(tree);
        self.load_commit_files(cx);
    }

    fn expand_file(&mut self, index: usize) {
        if !self.tree.previews.is_expanded(index) {
            self.tree.previews.expand(index);
            self.summary.remeasure_file(index);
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
            header: cx.new(|cx| WorkspaceHeader::new(&owner, window, cx)),
            tab_drag: cx.new(|_| TabDrag::new(owner.downgrade())),
            #[cfg(test)]
            render_count: 0,
            pending_paths: Vec::new(),
            pending_ssh: VecDeque::new(),
            focus,
            tab_focus: cx.focus_handle(),
            files_focus: cx.focus_handle(),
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
            last_ssh: None,
            #[cfg(unix)]
            warm_hosts: Vec::new(),
            settings_dirty: false,
            rewrite_approved: None,
            preferences: None,
            opening_preferences: None,
            app_icons: RefCell::default(),
        };
        cx.on_app_quit(|this, _| {
            #[cfg(unix)]
            this.warm_hosts.clear();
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
        if tab.tree.page == page {
            return;
        }
        tab.open_page(page, cx);
        self.removal.cancel();
        self.focus.focus(window, cx);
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

    fn reveal_change(&mut self, index: usize, window: &Window, cx: &mut Context<Self>) {
        let compact = self.compact_detail(window);
        let Some(tab) = self.tab_mut() else { return };
        tab.provisional_page = false;
        tab.tree.detail_file = None;
        tab.tree.file_selection.select(index);
        tab.expand_file(index);
        tab.summary.reveal(index, compact);
        self.removal.cancel();
        cx.notify();
    }

    fn select_file(
        &mut self,
        index: usize,
        pin: Option<gpui::Pixels>,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab_mut() else { return };
        tab.provisional_page = false;
        if let Some(top) = pin {
            tab.summary.align_file(index, top);
        }
        tab.files.reveal(&tab.tree, index);
        let change = tab.tree.file_selection.click(
            index,
            modifiers.shift,
            modifiers.secondary(cx),
            |file| tab.summary.file_row(file),
        );
        match change {
            SelectionChange::Toggle => {
                tab.tree.previews.toggle(index);
                tab.summary.remeasure_file(index);
            }
            SelectionChange::Range { positions, additive } => {
                tab.tree.previews.expand_selection(tab.summary.files_in(positions), additive);
                tab.summary.remeasure();
            }
        }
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
            tab.expand_file(index);
            tab.files.reveal(&tab.tree, index);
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

    #[cfg(target_os = "macos")]
    fn focus_herdr(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(tree) = self.tree() else { return };
        let repo = tree.repo.clone();
        self.run(
            window,
            cx,
            move || gitui_rs::repository_app::herdr::focus(&repo),
            |_, (), _, _| {},
        );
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
        let repo = tree.repo.clone();
        let before = tree.catalog.clone();
        let page = tree.page;
        let clear_message = matches!(action, Update::Commit(..));
        let refresh = matches!(action, Update::Refresh);
        let command = match &action {
            Update::Refresh => "Refresh repository",
            Update::Commit(CommitMode::Normal, _) => "git commit",
            Update::Commit(CommitMode::Amend, _) => "git commit --amend",
            Update::Commit(CommitMode::NoVerify, _) => "git commit --no-verify",
            Update::Commit(CommitMode::AmendNoVerify, _) => "git commit --amend --no-verify",
        };
        self.replace(window, cx, command, clear_message, refresh, move || {
            if let Update::Commit(mode, message) = action {
                repo.commit_with_mode(mode, &message)?;
            }
            Worktree::load_with_page(repo, before.filter.clone(), |next| match page {
                Page::Compare { .. } if refresh => page.remap(&before, next),
                _ => next.initial_page(),
            })
            .context("Refresh failed; use ⌘R to reload.")
        });
    }

    fn press_removal(
        &mut self,
        selection: ChangeSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get(self.active).and_then(ProjectTab::loaded) else { return };
        if self.busy || tab.tree.page != Page::Working {
            return;
        }
        if let Some((action, plan)) = self.removal.take(selection) {
            let command = match action {
                RemovalAction::Discard => "Discard changes",
                RemovalAction::Delete => "Delete untracked files",
            };
            self.mutate_worktree(command, window, cx, move |_| plan.apply(trash::put));
            return;
        }
        let Some((action, files)) = selection.removal(&tab.tree.catalog.status.changes) else {
            cx.notify();
            return;
        };
        let repo = tab.tree.repo.clone();
        let tab_id = tab.message.entity_id();
        self.run(
            window,
            cx,
            move || Ok((repo.prepare_removal(action, &files)?, files)),
            move |this, (plan, files), _, _| {
                if this.tab().is_some_and(|tab| {
                    tab.message.entity_id() == tab_id
                        && tab.tree.page == Page::Working
                        && selection.files(&tab.tree.catalog.status.changes) == files
                }) {
                    this.removal.complete(selection, (action, plan));
                }
            },
        );
        self.removal.prepare(selection);
    }

    fn mutate_worktree(
        &mut self,
        command: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce(&Repository) -> Result<()> + Send + 'static,
    ) {
        let Some(tab) = self.tab() else { return };
        let tab_id = tab.message.entity_id();
        let repo = tab.tree.repo.clone();
        let filter = tab.tree.catalog.filter.clone();
        self.run_command(
            command,
            window,
            cx,
            move || {
                let outcome = work(&repo);
                let tree =
                    Worktree::load(repo, filter).context("Refresh failed; press ⌘R to retry.");
                Ok((outcome, tree))
            },
            move |this, (outcome, tree), window, cx| {
                let error = match (outcome, tree) {
                    (outcome, Ok(tree)) => {
                        this.replace_tree(tree).refresh_error = None;
                        outcome.err()
                    }
                    (Ok(()), Err(error)) => Some(error),
                    (Err(error), Err(refresh)) => Some(error.context(format!("{refresh:#}"))),
                };
                if let Some(error) = error {
                    this.command_failed(tab_id, Command::Other(command), error, window, cx);
                }
            },
        );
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
                tab.ai_job.take();
                tab.ai_edit = None;
                tab.ai_error = None;
                tab.ai_retry = None;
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
