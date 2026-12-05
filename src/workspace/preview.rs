use gitui_rs::patch::Preview;
use gpui::Context;

use super::{Tab, Workspace};

const MAX_JOBS: usize = 4;

impl Tab {
    fn needs_preview(&self, index: usize) -> bool {
        self.preview_jobs.len() < MAX_JOBS
            && !self.preview_jobs.contains_key(&index)
            && matches!(self.tree.previews.get(index), Some(Preview::Loading))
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
                if let Some(tab) = this
                    .tabs
                    .iter_mut()
                    .find(|tab| tab.message.entity_id() == id)
                {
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
