use std::sync::Arc;

use anyhow::Context as _;
use gitui_rs::{
    git::{Repository, SyncAction},
    session::ProjectLocation,
};
use gpui::{Context, Window};

use super::{Catalog, Command, Page, Workspace, Worktree};

impl Workspace {
    pub(super) fn push_in_progress(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|tab| self.pushes.contains(&tab.location))
    }

    pub(super) fn toolbar_status(&self) -> Option<&'static str> {
        if self.push_in_progress() {
            return Some("Pushing…");
        }
        match self.index_edit_files {
            Some(1) => None,
            Some(_) => Some("Saving…"),
            None if self.busy => Some("Working…"),
            None => self.sync_status,
        }
    }

    pub(super) fn sync_available(&self) -> bool {
        !self.busy && !self.push_in_progress()
    }

    pub(super) fn sync(&mut self, action: SyncAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) =
            self.tab().filter(|tab| self.sync_available() && tab.tree.catalog.sync.allows(action))
        else {
            return;
        };
        let (repo, catalog) = (tab.tree.repo.clone(), tab.tree.catalog.clone());
        let (label, warning) = match action {
            SyncAction::ForcePush => ("push --force", "This can overwrite commits on the remote."),
            SyncAction::ForcePushWithLease => (
                "push --force-with-lease",
                "This can overwrite remote commits, but Git refuses if the remote differs from the local tracking ref.",
            ),
            _ => return self.run_sync(action, repo, catalog, window, cx),
        };
        let Some(upstream) = catalog.sync.upstream_label() else { return };
        Self::confirm(
            &format!("{label} to {upstream}?"),
            warning,
            label,
            window,
            cx,
            move |this, window, cx| {
                this.run_sync(action, repo, catalog, window, cx);
            },
        );
    }

    fn run_sync(
        &mut self,
        action: SyncAction,
        repo: Repository,
        catalog: Arc<Catalog>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.sync_available() || !self.tree().is_some_and(|tree| tree.repo.same_location(&repo))
        {
            return;
        }
        let status = match action {
            SyncAction::Fetch => "Fetch complete",
            SyncAction::Pull => "Pull complete",
            _ => return self.run_push(action, repo, catalog, window, cx),
        };
        let tab = self.tab().unwrap();
        let selected = match tab.tree.page {
            Page::Commit(index) | Page::Compare { head: index, .. } => {
                Some(tab.tree.catalog.commits[index].id().to_owned())
            }
            Page::Working => None,
        };
        let tab = tab.message.entity_id();
        let command = Command::Sync(action, catalog.sync.clone());
        self.run_result(
            window,
            cx,
            move || {
                repo.sync(action, &catalog.sync)?;
                let tree = Worktree::load_with_page(repo, catalog.filter.clone(), |next| {
                    if action == SyncAction::Pull {
                        next.pull_page(selected.as_deref())
                    } else {
                        next.initial_page()
                    }
                });
                Ok(tree.context("Sync completed; use ⌘R to reload."))
            },
            move |this, result, window, cx| match result {
                Ok(Ok(tree)) => {
                    let tab = this.replace_tree(tree);
                    if action == SyncAction::Pull
                        && let Page::Commit(index) = tab.tree.page
                    {
                        tab.scroll_to_commit(index);
                    }
                    this.refresh_ci(cx);
                    this.sync_status = Some(status);
                }
                Ok(Err(error)) => this.error = Some(format!("{error:#}")),
                Err(error) => this.command_failed(tab, command, error, window, cx),
            },
        );
    }

    fn run_push(
        &mut self,
        action: SyncAction,
        repo: Repository,
        catalog: Arc<Catalog>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self.tab().unwrap().message.entity_id();
        let location = ProjectLocation::from(&repo);
        self.pushes.insert(location.clone());
        self.error_panel = None;
        self.error = None;
        self.sync_status = None;
        cx.notify();

        // Ref changes are picked up by the watcher without replacing the current page.
        let targets = catalog.sync.clone();
        let push = cx.background_executor().spawn({
            let repo = repo.clone();
            async move { repo.sync(action, &targets) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = push.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.pushes.remove(&location);
                match result {
                    Ok(()) => {
                        this.push_complete(tab, &catalog, cx);
                        if !repo.is_local() {
                            this.refresh_ssh_refs(repo, cx);
                        }
                    }
                    Err(error) => {
                        let command = Command::Sync(action, catalog.sync.clone());
                        this.command_failed(tab, command, error, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
