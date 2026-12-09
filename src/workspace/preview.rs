use anyhow::Result;
use gitui_rs::patch::Patch;
use gpui::Context;

use super::{Page, Tab, Workspace};

const MAX_JOBS: usize = 4;

impl Tab {
    fn needs_preview(&self, index: usize) -> bool {
        self.preview_jobs.len() < MAX_JOBS
            && !self.preview_jobs.contains_key(&index)
            && self.tree.previews.needs_load(index)
    }

    pub(super) fn finish_preview(&mut self, index: usize, patch: Result<Patch>) {
        if self.tree.previews.finish(index, patch) {
            self.summary.remeasure_file(index);
        }
    }

    pub(super) fn load_commit_stats(&mut self, cx: &mut Context<Workspace>) {
        let Page::Commit(index) = self.tree.page else {
            return;
        };
        if self.tree.commit_files.is_empty() {
            return;
        }
        let (repo, commits) = (self.tree.repo.clone(), self.tree.catalog.commits.clone());
        let id = commits[index].id().to_owned();
        let task =
            cx.background_executor().spawn(async move { repo.commit_files(&commits[index]) });
        let tab_id = self.message.entity_id();
        self.commit_stats_job = Some(cx.spawn(async move |this, cx| {
            let files = task.await;
            let _ = this.update(cx, |this, cx| {
                let Some(tab) = this.tab_by_id(tab_id) else {
                    return;
                };
                tab.commit_stats_job.take();
                if let (Page::Commit(index), Ok(files)) = (tab.tree.page, files)
                    && tab.tree.catalog.commits[index].id() == id
                {
                    tab.tree.commit_files = files.into();
                    cx.notify();
                }
            });
        }));
    }
}

impl Workspace {
    pub(super) fn request_preview(&self, index: usize, cx: &mut Context<Self>) {
        if self.busy || !self.tab().is_some_and(|tab| tab.needs_preview(index)) {
            return;
        }
        let workspace = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = workspace.update(cx, |this, cx| this.load_preview(index, cx));
        });
    }

    fn load_preview(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(tab) = self.tab_mut() else { return };
        if !tab.needs_preview(index) {
            return;
        }
        let load = tab.tree.patch_job(index);
        let task = cx.background_executor().spawn(async move { load() });
        let id = tab.message.entity_id();
        let job = cx.spawn(async move |this, cx| {
            let patch = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(tab) = this.tab_by_id(id) {
                    tab.preview_jobs.remove(&index);
                    tab.finish_preview(index, patch);
                    cx.notify();
                }
            });
        });
        tab.preview_jobs.insert(index, job);
    }
}
