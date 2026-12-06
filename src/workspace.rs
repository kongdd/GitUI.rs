mod github;
mod preview;
mod projects;
mod view;
mod watch;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

use anyhow::{Context as _, Result};
use gitui_rs::chrome::{
    ChangeSelection, DiscardConfirmation, FileDirection, repo_name, step_detail_file,
};
use gitui_rs::git::{
    Change, ChangedFile, CommitMode, CommitSummary, LineStats, PendingStats, RefGroup, Reference,
    Repository, Status, SyncAction, SyncTargets,
};
use gitui_rs::history_graph::HistoryGraph;
use gitui_rs::patch::Previews;
use gitui_rs::settings::Settings;
use gpui::{
    Context, Entity, FocusHandle, PathPromptOptions, PromptLevel, ScrollHandle, SharedString, Task,
    Window,
};
use gpui_component::input::TextareaState;

use view::Summary;

pub struct Workspace {
    tabs: Vec<Tab>,
    active: usize,
    watch: Option<Task<()>>,
    tab_scroll: ScrollHandle,
    pending_paths: Vec<PathBuf>,
    focus: FocusHandle,
    discard: DiscardConfirmation,
    busy: bool,
    error: Option<String>,
    sync_status: Option<&'static str>,
    settings: Settings,
    settings_dirty: bool,
}

struct Tab {
    tree: Worktree,
    summary: Summary,
    detail_scroll: ScrollHandle,
    preview_jobs: HashMap<usize, Task<()>>,
    message: Entity<TextareaState>,
    open_groups: HashSet<&'static str>,
    split_diff: bool,
}

#[derive(PartialEq, Eq)]
struct Catalog {
    status: Status,
    pending_stats: PendingStats,
    locations: Arc<[RefGroup]>,
    commits: Arc<[CommitSummary]>,
    graph: Arc<HistoryGraph>,
    has_head: bool,
    author: Option<String>,
    sync: Arc<SyncTargets>,
}

impl Catalog {
    fn load(repo: &Repository) -> Result<Self> {
        let status = repo.status()?;
        let (commits, head) = repo.branch_history()?;
        Ok(Self {
            graph: Arc::new(HistoryGraph::new(&commits, head.as_deref())),
            pending_stats: status.pending_stats(),
            status,
            locations: repo.locations()?.into(),
            commits: commits.into(),
            has_head: head.is_some(),
            author: repo.author_identity().ok(),
            sync: Arc::new(repo.sync_targets()?),
        })
    }

    fn with_status(&self, status: Status) -> Self {
        Self {
            pending_stats: status.pending_stats(),
            status,
            locations: self.locations.clone(),
            commits: self.commits.clone(),
            graph: self.graph.clone(),
            has_head: self.has_head,
            author: self.author.clone(),
            sync: self.sync.clone(),
        }
    }

    fn commit_refs(&self, index: usize) -> impl Iterator<Item = (&RefGroup, &Reference)> {
        let commit = &self.commits[index];
        self.locations.iter().flat_map(move |group| {
            group
                .refs
                .iter()
                .filter(move |reference| reference.points_to(commit))
                .map(move |reference| (group, reference))
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Working,
    Commit(usize),
}

struct Worktree {
    repo: Repository,
    catalog: Arc<Catalog>,
    page: Page,
    commit_files: Arc<[ChangedFile]>,
    previews: Previews,
    detail_file: Option<usize>,
}

enum Update {
    Refresh,
    Index(Vec<Change>),
    Discard(Vec<Change>),
    Commit(CommitMode, SharedString),
}

enum SyncResult {
    Updated(Worktree),
    Preview(String),
}

impl Worktree {
    fn load(repo: Repository, preferred: Option<&Change>) -> Result<Self> {
        let catalog = Arc::new(Catalog::load(&repo)?);
        let page = if catalog.status.has_changes() {
            Page::Working
        } else {
            catalog.graph.head.map_or(Page::Working, Page::Commit)
        };
        let mut tree = Self::show(repo, catalog, page)?;
        if let Some(file) = preferred {
            let changes = &tree.catalog.status.changes;
            if let Some(index) = changes
                .iter()
                .position(|change| change.area == file.area && change.file.path == file.file.path)
                .or_else(|| {
                    changes
                        .iter()
                        .position(|change| change.file.path == file.file.path)
                })
            {
                tree.previews.expand(index);
            }
        }
        Ok(tree)
    }

    fn show(repo: Repository, catalog: Arc<Catalog>, page: Page) -> Result<Self> {
        let commit_files = match page {
            Page::Working => Arc::default(),
            Page::Commit(index) => repo.commit_files(&catalog.commits[index])?.into(),
        };
        Ok(Self {
            repo,
            catalog,
            page,
            commit_files,
            previews: Previews::default(),
            detail_file: None,
        })
    }

    fn commit_totals(&self) -> LineStats {
        LineStats::total(self.commit_files.iter()).unwrap_or_default()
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

    fn patch_job(&self, index: usize) -> impl FnOnce() -> Result<String> + Send + 'static {
        let repo = self.repo.clone();
        let catalog = self.catalog.clone();
        let files = self.commit_files.clone();
        let page = self.page;
        move || match page {
            Page::Working => repo.diff(&catalog.status.changes[index]),
            Page::Commit(commit) => repo.commit_diff(&catalog.commits[commit], &files[index].path),
        }
    }
}

impl Workspace {
    pub fn new(paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        window.set_window_title("GitUI");
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let (settings, error) = match Settings::path().as_deref().map(Settings::load).transpose() {
            Ok(settings) => (settings.unwrap_or_default(), None),
            Err(error) => (
                Settings::default(),
                Some(format!("Could not load settings: {error:#}")),
            ),
        };
        let mut workspace = Self {
            tabs: Vec::new(),
            active: 0,
            watch: None,
            tab_scroll: ScrollHandle::new(),
            pending_paths: Vec::new(),
            focus,
            discard: DiscardConfirmation::default(),
            busy: false,
            error,
            sync_status: None,
            settings,
            settings_dirty: false,
        };
        workspace.restore(paths, window, cx);
        workspace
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
        if let Some(path) = Settings::path()
            && let Err(error) = self.settings.save(&path)
        {
            self.error = Some(format!("Could not save settings: {error:#}"));
            cx.notify();
        }
    }

    fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    fn tree(&self) -> Option<&Worktree> {
        self.tab().map(|tab| &tab.tree)
    }

    fn switch_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.busy && index < self.tabs.len() && self.active != index {
            self.activate_tab(index, window, cx);
            self.save_session();
        }
    }

    fn activate_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.discard.cancel();
        self.active = index;
        self.watch_active(cx);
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

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || index >= self.tabs.len() {
            return;
        }
        if self.tabs[index].message.read(cx).value().trim().is_empty() {
            self.remove_tab(index, window, cx);
            return;
        }
        self.discard.cancel();
        self.busy = true;
        cx.notify();
        let answer = window.prompt(
            PromptLevel::Warning,
            "Discard commit draft?",
            None,
            &["Keep Tab", "Discard Draft"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let discard = answer.await.ok() == Some(1);
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                if discard {
                    this.remove_tab(index, window, cx);
                }
                this.open_pending(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn remove_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.remove(index);
        self.activate_tab(
            gitui_rs::chrome::tab_after_close(self.active, index, self.tabs.len()),
            window,
            cx,
        );
        self.save_session();
    }

    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.discard.cancel();
        self.busy = true;
        cx.notify();
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open Git Repository".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = prompt.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => this.open(paths, window, cx),
                    Ok(Ok(_)) => {}
                    Ok(Err(error)) => this.error = Some(error.to_string()),
                    Err(error) => this.error = Some(error.to_string()),
                }
                this.open_pending(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn navigate(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tree) = self.tree() else { return };
        if page != tree.page {
            let (repo, catalog) = (tree.repo.clone(), tree.catalog.clone());
            self.focus.focus(window, cx);
            self.replace(window, cx, false, move || {
                Worktree::show(repo, catalog, page)
            });
        }
    }

    fn toggle_group(&mut self, group: &'static str, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if !tab.open_groups.remove(group) {
            tab.open_groups.insert(group);
        }
        cx.notify();
    }

    fn select_file(&mut self, index: usize, pin: Option<gpui::Pixels>, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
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
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if let Some(index) = file {
            if !tab.tree.previews.is_expanded(index) {
                tab.tree.previews.expand(index);
                tab.summary.remeasure_file(index);
            }
            tab.detail_scroll.scroll_to_item(index);
        }
        tab.tree.detail_file = file;
        self.discard.cancel();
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

    fn set_diff_layout(&mut self, split: bool, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[self.active];
        if tab.split_diff != split {
            tab.split_diff = split;
            tab.summary.remeasure();
            cx.notify();
        }
    }

    fn toggle_all_files(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let count = tab.tree.file_count();
        tab.tree.previews.toggle_all(count);
        tab.summary.remeasure();
        cx.notify();
    }

    fn commit(&mut self, mode: CommitMode, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tab() else { return };
        let catalog = &tab.tree.catalog;
        let message = tab.message.read(cx).value();
        if mode.allows(catalog.status.commit_state(), catalog.has_head, &message) {
            self.update(Update::Commit(mode, message), window, cx);
        }
    }

    fn update(&mut self, action: Update, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tree) = self.tree() else { return };
        let repo = tree.repo.clone();
        let clear_message = matches!(action, Update::Commit(..));
        self.replace(window, cx, clear_message, move || {
            let preferred = match action {
                Update::Refresh => None,
                Update::Index(files) => {
                    repo.change_index_batch(&files)?;
                    match files.as_slice() {
                        [file] => Some(file.clone()),
                        _ => None,
                    }
                }
                Update::Discard(files) => {
                    repo.discard_changes(&files)?;
                    None
                }
                Update::Commit(mode, message) => {
                    repo.commit_with_mode(mode, &message)?;
                    None
                }
            };
            Worktree::load(repo, preferred.as_ref()).context("Refresh failed; use ⌘R to reload.")
        });
    }

    fn press_discard(
        &mut self,
        selection: ChangeSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        if self.busy || tab.tree.page != Page::Working {
            return;
        }
        if let Some(files) = self
            .discard
            .press(selection, &tab.tree.catalog.status.changes)
        {
            self.update(Update::Discard(files), window, cx);
        } else {
            cx.notify();
        }
    }

    fn sync(&mut self, action: SyncAction, window: &Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tab() else { return };
        let (repo, catalog) = (tab.tree.repo.clone(), tab.tree.catalog.clone());
        self.run(
            window,
            cx,
            move || {
                if let Some(details) = repo.sync(action, &catalog.sync)? {
                    return Ok(SyncResult::Preview(details));
                }
                let tree =
                    Worktree::load(repo, None).context("Sync completed; use ⌘R to reload.")?;
                Ok(SyncResult::Updated(tree))
            },
            move |this, result, window, cx| match result {
                SyncResult::Updated(tree) => {
                    this.replace_tree(tree);
                    this.sync_status = Some(match action {
                        SyncAction::Fetch => "Fetch complete",
                        SyncAction::Pull => "Pull complete",
                        SyncAction::Push => "Push complete",
                        SyncAction::CheckPush => unreachable!(),
                    });
                }
                SyncResult::Preview(details) => {
                    let response = window.prompt(
                        PromptLevel::Info,
                        "Push check passed",
                        Some(&details),
                        &["OK"],
                        cx,
                    );
                    cx.spawn(async move |_, _| {
                        let _ = response.await;
                    })
                    .detach();
                }
            },
        );
    }

    fn replace_tree(&mut self, tree: Worktree) -> &mut Tab {
        let tab = &mut self.tabs[self.active];
        tab.preview_jobs.clear();
        tab.summary = Summary::new(&tree);
        tab.detail_scroll = ScrollHandle::new();
        tab.tree = tree;
        tab
    }

    fn replace(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        clear_message: bool,
        work: impl FnOnce() -> Result<Worktree> + Send + 'static,
    ) {
        self.run(window, cx, work, move |this, tree, window, cx| {
            let tab = this.replace_tree(tree);
            if clear_message {
                tab.message
                    .update(cx, |message, cx| message.set_value("", window, cx));
            }
        });
    }

    fn run<T: Send + 'static>(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        finish: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy {
            return;
        }
        self.discard.cancel();
        self.busy = true;
        self.error = None;
        self.sync_status = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move { work() });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(result) => finish(this, result, window, cx),
                    Err(error) => this.error = Some(format!("{error:#}")),
                }
                this.open_pending(window, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
