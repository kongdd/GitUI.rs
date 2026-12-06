use gitui_rs::patch::Preview;
use gpui::Context;

use super::{Page, Tab, Workspace};

const MAX_JOBS: usize = 4;

impl Tab {
    pub(super) fn markdown_preview(&self, index: usize) -> Option<bool> {
        let Preview::Ready(Ok(patch)) = self.tree.previews.get(index)? else { return None };
        patch
            .has_markdown_preview()
            .then(|| self.markdown_previews.contains(&self.tree.file(index).0.path))
    }

    fn needs_preview(&self, index: usize) -> bool {
        self.preview_jobs.len() < MAX_JOBS
            && !self.preview_jobs.contains_key(&index)
            && self.tree.previews.needs_load(index)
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
    pub(super) fn toggle_markdown_preview(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        let Some(rendered) = tab.markdown_preview(index) else { return };
        let path = &tab.tree.file(index).0.path;
        if rendered {
            tab.markdown_previews.remove(path);
        } else {
            tab.markdown_previews.insert(path.clone());
        }
        tab.summary.remeasure();
        cx.notify();
    }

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
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if self.busy || !tab.needs_preview(index) {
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
                    if tab.tree.previews.finish(index, patch) {
                        tab.summary.remeasure_file(index);
                    }
                    cx.notify();
                }
            });
        });
        tab.preview_jobs.insert(index, job);
    }
}
