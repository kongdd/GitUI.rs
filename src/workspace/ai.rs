use gitui_rs::git::CommitState;
use gpui::{Context, PromptLevel, Window};

use super::{Page, Workspace};

impl Workspace {
    pub(super) fn generate_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active).and_then(super::ProjectTab::loaded_mut)
        else {
            return;
        };
        if self.busy
            || !tab.tree.repo.is_local()
            || tab.tree.page != Page::Working
            || tab.ai_job.is_some()
        {
            return;
        }
        if self.settings.ai.validate().is_err() {
            Self::prompt_for_ai_settings(window, cx);
            return;
        }
        tab.ai_error = match tab.tree.catalog.status.commit_state() {
            CommitState::Empty => Some("Stage changes before generating a commit message.".into()),
            CommitState::Conflicted => {
                Some("Resolve conflicts before generating a commit message.".into())
            }
            CommitState::Ready(_) => None,
        };
        if tab.ai_error.is_some() {
            cx.notify();
            return;
        }
        let settings = self.settings.ai.clone();
        let repo = tab.tree.repo.clone();
        let id = tab.message.entity_id();
        let draft = tab.message.read(cx).value();
        let task =
            cx.background_executor().spawn(async move { settings.generate_commit_message(&repo) });
        tab.ai_job = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(tab) = this.tab_by_id(id) else { return };
                tab.ai_job.take();
                match result {
                    Ok(message) if tab.message.read(cx).value() == draft => {
                        tab.message.update(cx, |state, cx| state.set_value(message, window, cx));
                    }
                    Ok(_) => {}
                    Err(error) => tab.ai_error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn prompt_for_ai_settings(window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            PromptLevel::Info,
            "Set up AI commit messages",
            Some("Enter an API URL and a model in Settings → AI."),
            &["Open Settings…", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await.ok() == Some(0) {
                let _ = this.update(cx, |this, cx| this.open_preferences(true, cx));
            }
        })
        .detach();
    }
}
