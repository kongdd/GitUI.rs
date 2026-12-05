mod preview;
mod projects;
mod view;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

use anyhow::{Context as _, Result};
use gitui_rs::chrome::{FileDirection, repo_name, step_detail_file};
use gitui_rs::git::{
    Change, ChangedFile, CommitSummary, LineStats, RefGroup, Reference, Repository, Status,
    SyncAction, SyncTargets,
};
use gitui_rs::patch::Previews;
use gpui::{
    Context, Entity, FocusHandle, PathPromptOptions, PromptLevel, ScrollHandle, SharedString, Task,
    Window,
};
use gpui_component::input::TextareaState;

use view::Summary;

pub struct Workspace {
    tabs: Vec<Tab>,
    active: usize,
    tab_scroll: ScrollHandle,
    pending_paths: Vec<PathBuf>,
    focus: FocusHandle,
    busy: bool,
    error: Option<String>,
    sync_status: Option<&'static str>,
    show_locations: bool,
}

struct Tab {
    tree: Worktree,
    summary: Summary,
    detail_scroll: ScrollHandle,
    preview_jobs: HashMap<usize, Task<()>>,
    message: Entity<TextareaState>,
    open_groups: HashSet<&'static str>,
}

struct Catalog {
    status: Status,
    locations: Vec<RefGroup>,
    commits: Vec<CommitSummary>,
    author: Option<String>,
    sync: SyncTargets,
}

impl Catalog {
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
    Index(Change),
    Commit(SharedString),
}

enum SyncResult {
    Updated(Worktree),
    Preview(String),
}

impl Worktree {
    fn load(repo: Repository, preferred: Option<&Change>) -> Result<Self> {
        let catalog = Arc::new(Catalog {
            status: repo.status()?,
            locations: repo.locations()?,
            commits: repo.recent_commits()?,
            author: repo.author_identity().ok(),
            sync: repo.sync_targets()?,
        });
        let page = if catalog.status.changes.is_empty() && !catalog.commits.is_empty() {
            Page::Commit(0)
        } else {
            Page::Working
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
        self.commit_files.iter().filter_map(|file| file.stats).fold(
            LineStats {
                additions: 0,
                deletions: 0,
            },
            |total, file| LineStats {
                additions: total.additions + file.additions,
                deletions: total.deletions + file.deletions,
            },
        )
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
        let mut workspace = Self {
            tabs: Vec::new(),
            active: 0,
            tab_scroll: ScrollHandle::new(),
            pending_paths: Vec::new(),
            focus,
            busy: false,
            error: None,
            sync_status: None,
            show_locations: true,
        };
        workspace.restore(paths, window, cx);
        workspace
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
        self.active = index;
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

    fn select_file(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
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

    fn toggle_all_files(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let count = tab.tree.file_count();
        tab.tree.previews.toggle_all(count);
        tab.summary.remeasure();
        cx.notify();
    }

    fn update(&mut self, action: Update, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tree) = self.tree() else { return };
        let repo = tree.repo.clone();
        self.replace(window, cx, matches!(action, Update::Commit(_)), move || {
            let preferred = match action {
                Update::Refresh => None,
                Update::Index(file) => {
                    repo.change_index(&file)?;
                    Some(file)
                }
                Update::Commit(message) => {
                    repo.commit(&message)?;
                    None
                }
            };
            Worktree::load(repo, preferred.as_ref()).context("Refresh failed; use ⌘R to reload.")
        });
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
