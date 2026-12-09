use std::sync::Arc;

use anyhow::Result;
use futures_util::FutureExt;
use gitui_rs::{git::Repository, settings::Settings};
use gpui::{AsyncApp, BackgroundExecutor, Context, WeakEntity};

use super::{
    Catalog, PendingPage, Preload, Project, ProjectTab, Workspace, Worktree, load_local_catalog,
    open_local,
};

fn preload<T: Clone + Send + 'static>(
    executor: &BackgroundExecutor,
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Preload<T> {
    executor.spawn(async move { work().map_err(Arc::new) }).shared()
}

impl ProjectTab {
    pub(super) fn load_page(
        &mut self,
        settings: Settings,
        executor: &BackgroundExecutor,
    ) -> Option<Preload<(Repository, Catalog)>> {
        let Project::Pending { path, page } = &mut self.project else { return None };
        match page {
            PendingPage::Ready(_) => None,
            PendingPage::Loading(load) => Some(load.clone()),
            PendingPage::Empty => {
                let path = path.clone();
                let load =
                    preload(executor, move || load_local_catalog(open_local(&path)?, &settings));
                *page = PendingPage::Loading(load.clone());
                Some(load)
            }
        }
    }
}

impl Workspace {
    pub(super) fn preload_tabs(&self, start: usize, cx: &mut Context<Self>) {
        let pending: Vec<_> = self.tabs[start..]
            .iter()
            .filter(|tab| tab.loaded().is_none())
            .map(|tab| tab.id)
            .collect();
        if pending.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            for &id in &pending {
                Self::preload_page(&this, cx, id).await?;
            }
            // Prepare every first page before walking any inactive repository's history.
            for id in pending {
                Self::preload_history(&this, cx, id).await?;
            }
            Ok::<(), anyhow::Error>(())
        })
        .detach();
    }

    fn project_tab_mut(&mut self, id: u64) -> Option<&mut ProjectTab> {
        let index = self.tab_position(id)?;
        self.tabs.get_mut(index)
    }

    async fn preload_page(this: &WeakEntity<Self>, cx: &mut AsyncApp, id: u64) -> Result<()> {
        let load = this.update(cx, |this, cx| {
            let settings = this.settings.clone();
            this.project_tab_mut(id)?.load_page(settings, cx.background_executor())
        })?;
        let Some(load) = load else { return Ok(()) };
        let result = load.clone().await;
        this.update(cx, |this, cx| {
            if this.busy && this.tabs.get(this.active).is_some_and(|tab| tab.id == id) {
                return; // The waiting click owns the result.
            }
            let Some(tab) = this.project_tab_mut(id) else { return };
            if let Project::Pending { page, .. } = &mut tab.project
                && let PendingPage::Loading(current) = page
                && current.ptr_eq(&load)
            {
                *page = result.map_or(PendingPage::Empty, |(repo, catalog)| {
                    PendingPage::Ready(Box::new(Worktree::from_catalog(repo, catalog)))
                });
                this.header.update(cx, |_, cx| cx.notify());
            }
        })
    }

    async fn preload_history(this: &WeakEntity<Self>, cx: &mut AsyncApp, id: u64) -> Result<()> {
        let load = this.update(cx, |this, cx| {
            let tab = this.project_tab_mut(id)?;
            let Project::Pending { page: PendingPage::Ready(tree), .. } = &tab.project else {
                return None;
            };
            let repo = tree.repo.clone();
            let filter = tree.catalog.filter.clone();
            let load = preload(cx.background_executor(), move || {
                Catalog::load_with_status(&repo, filter, None, Repository::status_paths)
            });
            tab.history_preload = Some(load.clone());
            Some(load)
        })?;
        let Some(load) = load else { return Ok(()) };
        let result = load.await;
        this.update(cx, |this, cx| {
            let Some(tab) = this.project_tab_mut(id) else { return };
            if let Project::Pending { page: PendingPage::Ready(tree), .. } = &mut tab.project {
                tab.history_preload = None;
                if let Ok(catalog) = result {
                    let changed = tree.catalog.status.has_changes() != catalog.status.has_changes();
                    **tree = Worktree::from_catalog(tree.repo.clone(), catalog);
                    if changed {
                        this.header.update(cx, |_, cx| cx.notify());
                    }
                }
            }
        })
    }
}
