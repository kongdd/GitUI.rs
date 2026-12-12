use std::path::PathBuf;

use gitui_rs::git::{Repository, WorktreeAction, WorktreeArchive, WorktreeEntry, WorktreeList};
use gpui::{Context, PathPromptOptions, Window};

use super::Workspace;

#[derive(Clone, Copy)]
pub(in crate::workspace) enum SectionAction {
    Add,
    Repair,
    Prune,
    Restore,
    CleanExpired,
}

impl SectionAction {
    pub(in crate::workspace) fn available(list: &WorktreeList) -> Vec<Self> {
        let mut actions = vec![Self::Add];
        if list.entries.iter().any(|e| !e.main && !e.available) {
            actions.push(Self::Repair);
        }
        if list.entries.iter().any(|e| e.prunable && !e.locked) {
            actions.push(Self::Prune);
        }
        if !list.archives.is_empty() {
            actions.push(Self::Restore);
        }
        if list.archives.iter().any(WorktreeArchive::expired) {
            actions.push(Self::CleanExpired);
        }
        actions
    }

    pub(in crate::workspace) fn label(self) -> &'static str {
        match self {
            Self::Add => "Add Worktree…",
            Self::Repair => "Repair Worktree…",
            Self::Prune => "Prune Worktrees…",
            Self::Restore => "Restore Worktree Archive…",
            Self::CleanExpired => "Clean Expired Worktree Archives…",
        }
    }
}

impl Workspace {
    pub(in crate::workspace) fn row_actions(
        &self,
        entry: &WorktreeEntry,
        current: bool,
    ) -> Vec<WorktreeAction> {
        if self.busy {
            return Vec::new();
        }
        let mut actions = entry.actions(current);
        if self.local_tab_index(&entry.path).is_some() {
            actions.retain(|a| *a != WorktreeAction::Move);
        }
        actions
    }

    pub(in crate::workspace) fn worktree_section_action(
        &mut self,
        action: SectionAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tree) = self.tree().filter(|t| self.can_manage_worktrees(&t.repo)) else { return };
        let Some(list) = &tree.catalog.worktrees else { return };
        let repo = tree.repo.clone();
        match action {
            SectionAction::Add => self.show_add_worktree(window, cx),
            SectionAction::Repair => {
                let prompt = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("Choose the moved worktree".into()),
                });
                cx.spawn_in(window, async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = prompt.await
                        && let Some(path) = paths.into_iter().next()
                    {
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.run_maintenance(
                                "Repair Worktree",
                                repo,
                                window,
                                cx,
                                move |repo| repo.repair_worktree(&path),
                            );
                        });
                    }
                })
                .detach();
            }
            SectionAction::Prune => self.preview_prune(repo, window, cx),
            SectionAction::Restore => self.choose_archive(&list.archives, window, cx),
            SectionAction::CleanExpired => {
                let expired = list.archives.iter().filter(|a| a.expired()).cloned().collect();
                Self::confirm_cleanup(repo, expired, window, cx);
            }
        }
    }

    pub(super) fn choose_worktree_destination(
        &self,
        repo: Repository,
        source: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = source.parent() else { return };
        let prompt = cx.prompt_for_new_path(parent, source.file_name().and_then(|n| n.to_str()));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(destination))) = prompt.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.local_tab_index(&source).is_none() {
                        this.run_maintenance("Move Worktree", repo, window, cx, move |repo| {
                            repo.move_worktree(&source, &destination)
                        });
                    }
                });
            }
        })
        .detach();
    }

    fn preview_prune(&mut self, repo: Repository, window: &Window, cx: &mut Context<Self>) {
        let target = repo.clone();
        self.run_command(
            "Preview Prune",
            window,
            cx,
            move || target.preview_worktree_prune(),
            move |_, plan, window, cx| {
                let paths = plan.paths().iter()
                    .map(|path| gitui_rs::external_path(path).display().to_string())
                    .collect::<Vec<_>>()
                    .join("\n");
                let detail = format!(
                    "{paths}\n\nRemove these registrations and archive their metadata in the common \
                     Git directory (gitui-pruned-*). Repair moved worktrees or reconnect offline drives first."
                );
                Self::confirm(
                    "Prune Missing Worktrees?",
                    &detail,
                    "Prune",
                    window,
                    cx,
                    move |this, window, cx| {
                        this.run_maintenance("Prune Worktrees", repo, window, cx, move |repo| {
                            repo.prune_worktrees(&plan)
                        });
                    },
                );
            },
        );
    }

    pub(in crate::workspace) fn confirm_restore(
        &self,
        archive: WorktreeArchive,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tree) = self.tree() else { return };
        let repo = tree.repo.clone();
        let detail = format!(
            "{}\n\nRestore the Git registration, index and reflog, not deleted files. \
             If the directory moved, run Repair Worktree afterwards.",
            gitui_rs::external_path(archive.path()).display()
        );
        Self::confirm(
            "Restore Worktree Archive?",
            &detail,
            "Restore",
            window,
            cx,
            move |this, window, cx| {
                this.run_maintenance("Restore Worktree Archive", repo, window, cx, move |repo| {
                    repo.restore_worktree_archive(&archive)
                });
            },
        );
    }

    fn confirm_cleanup(
        repo: Repository,
        expired: Vec<WorktreeArchive>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if expired.is_empty() {
            return;
        }
        let paths = expired
            .iter()
            .map(|a| {
                let date = chrono::DateTime::<chrono::Local>::from(a.modified());
                format!(
                    "{}  {}",
                    date.format("%Y-%m-%d"),
                    gitui_rs::external_path(a.path()).display()
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let detail = format!("Only archives at least 30 days old will move to Trash.\n\n{paths}");
        Self::confirm(
            "Clean Expired Worktree Archives?",
            &detail,
            "Move to Trash",
            window,
            cx,
            move |this, window, cx| {
                this.run_maintenance("Clean Worktree Archives", repo, window, cx, move |repo| {
                    repo.trash_worktree_archives(&expired, crate::workspace::trash::put)
                });
            },
        );
    }

    fn run_maintenance(
        &mut self,
        label: &'static str,
        repo: Repository,
        window: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce(&Repository) -> anyhow::Result<()> + Send + 'static,
    ) {
        if self.can_manage_worktrees(&repo) {
            self.run_command(
                label,
                window,
                cx,
                move || {
                    work(&repo)?;
                    Ok(repo.worktrees())
                },
                |this, list, _, _| this.update_worktree_list(list),
            );
        }
    }
}
