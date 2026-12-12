use gitui_rs::{
    ai::{AiSettings, Cancellation, Format, Language},
    git::{CommitState, history::HistoryOperation},
};
use gpui::{App, AppContext, Context, PromptLevel, Task, Window};

use super::{Page, Tab, Workspace};

#[cfg(test)]
#[path = "../../tests/workspace/ai_composer.rs"]
mod tests;

pub(super) struct AiJob {
    cancel: Cancellation,
    _task: Task<()>,
}

impl AiJob {
    pub(super) fn run<V: 'static, T: Send + 'static>(
        window: &mut Window,
        cx: &mut Context<V>,
        work: impl FnOnce(Cancellation) -> T + Send + 'static,
        finish: impl FnOnce(&mut V, T, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let cancel = Cancellation::default();
        let token = cancel.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(async move { work(token) }).await;
            let _ = this.update_in(cx, |this, window, cx| finish(this, result, window, cx));
        });
        Self { cancel, _task: task }
    }
}

impl Drop for AiJob {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

pub(super) struct DraftEdit {
    before: String,
    after: String,
}

impl Tab {
    pub(super) fn can_restore_message(&self, cx: &App) -> bool {
        self.ai_job.is_none()
            && self.ai_edit.as_ref().is_some_and(|edit| self.message.read(cx).value() == edit.after)
    }

    fn apply_draft(&mut self, before: String, after: String, window: &mut Window, cx: &mut App) {
        if self.message.read(cx).value() != before || before == after {
            return;
        }
        self.message.update(cx, |input, cx| input.replace_all(after.clone(), window, cx));
        self.ai_edit = Some(DraftEdit { before, after });
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DraftAction {
    Generate,
    Rewrite,
    Cancel,
    Restore,
    Settings,
}

impl DraftAction {
    pub(super) fn menu(ready: bool, has_text: bool, running: bool, restore: bool) -> Vec<Self> {
        if running {
            return vec![Self::Cancel];
        }
        let mut items = Vec::new();
        if ready {
            if has_text {
                items.push(Self::Rewrite);
            }
            items.push(Self::Generate);
        }
        if restore {
            items.push(Self::Restore);
        }
        items
    }
}

#[derive(Clone)]
pub(super) enum Choice {
    Provider(String),
    Model(String),
    Language(Language),
    Format(Format),
}

impl Choice {
    fn apply(self, ai: &mut AiSettings) {
        match self {
            Self::Provider(url) => {
                ai.remember(vec![]);
                ai.switch_provider(&url);
            }
            Self::Model(model) => ai.model = model,
            Self::Language(language) => ai.language = language,
            Self::Format(format) => ai.format = format,
        }
        ai.remember(vec![]);
    }
}

impl Workspace {
    pub(super) fn draft_action(
        &mut self,
        action: DraftAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            DraftAction::Cancel => {
                if let Some(tab) = self.tab_mut() {
                    tab.ai_job.take();
                    cx.notify();
                }
            }
            DraftAction::Settings => self.open_preferences(true, cx),
            DraftAction::Restore => self.restore_message(window, cx),
            DraftAction::Generate | DraftAction::Rewrite => {
                self.start_generation(action == DraftAction::Rewrite, window, cx);
            }
        }
    }

    pub(super) fn choose_ai(&mut self, choice: Choice, cx: &mut Context<Self>) {
        let mut settings = self.settings.clone();
        choice.apply(&mut settings.ai);
        let result = settings.ai.validate().and_then(|_| self.store_preferences(settings, cx));
        if let Some(tab) = self.tab_mut() {
            tab.ai_error = result.err().map(|error| format!("{error:#}"));
            tab.ai_retry = None;
        }
        cx.notify();
    }

    pub(super) fn restore_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(tab) = self.tab_mut().filter(|tab| tab.can_restore_message(cx)) else { return };
        let edit = tab.ai_edit.take().unwrap();
        tab.message.update(cx, |input, cx| input.replace_all(edit.before, window, cx));
        tab.ai_error = None;
        tab.ai_retry = None;
        cx.notify();
    }

    pub(super) fn generate_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tab() else { return };
        let action = if tab.ai_job.is_some() {
            DraftAction::Cancel
        } else if tab.message.read(cx).value().trim().is_empty() {
            DraftAction::Generate
        } else {
            DraftAction::Rewrite
        };
        self.draft_action(action, window, cx);
    }

    fn start_generation(&mut self, use_draft: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tab() else { return };
        if self.busy
            || tab.tree.page != Page::Working
            || tab.ai_job.is_some()
            || tab.tree.catalog.operation == Some(HistoryOperation::Rebase)
        {
            return;
        }
        if self.settings.ai.validate().is_err() {
            Self::prompt_for_ai_settings(window, cx);
            return;
        }
        let settings = self.settings.ai.clone();
        let tab = self.tab_mut().unwrap();
        tab.ai_retry = None;
        tab.ai_error = match tab.tree.catalog.status.commit_state() {
            CommitState::Empty => Some("Stage changes before generating a commit message.".into()),
            CommitState::Conflicted => {
                Some("Resolve conflicts before generating a commit message.".into())
            }
            CommitState::Ready(_) => None,
        };
        cx.notify();
        if tab.ai_error.is_some() {
            return;
        }
        let repo = tab.tree.repo.clone();
        let id = tab.message.entity_id();
        let before = tab.message.read(cx).value().to_string();
        if use_draft && self.rewrite_approved.as_ref() != Some(&settings.api_url) {
            Self::confirm_rewrite(settings.api_url, id, before, window, cx);
            return;
        }
        let draft = if use_draft { before.clone() } else { String::new() };
        let job = AiJob::run(
            window,
            cx,
            move |cancel| settings.generate_draft(&repo, &draft, &cancel),
            move |this, result, window, cx| {
                let Some(tab) = this.tab_by_id(id) else { return };
                tab.ai_job.take();
                match result {
                    Ok(message) => tab.apply_draft(before, message, window, cx),
                    Err(error) => {
                        tab.ai_error = Some(format!("{error:#}"));
                        tab.ai_retry = Some(if use_draft {
                            DraftAction::Rewrite
                        } else {
                            DraftAction::Generate
                        });
                    }
                }
                cx.notify();
            },
        );
        self.tab_mut().unwrap().ai_job = Some(job);
    }

    fn confirm_rewrite(
        url: String,
        id: gpui::EntityId,
        draft: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let detail = format!(
            "Rewriting sends your draft and staged changes to {url}. Allow this for this session? To send only changes, right-click ✨ and choose Generate from Staged Changes."
        );
        Self::confirm(
            "Share the draft with AI?",
            &detail,
            "Allow and Rewrite",
            window,
            cx,
            move |this, window, cx| {
                let Some(tab) = this.tab() else { return };
                if this.settings.ai.api_url == url
                    && tab.message.entity_id() == id
                    && tab.message.read(cx).value() == draft
                {
                    this.rewrite_approved = Some(url);
                    this.start_generation(true, window, cx);
                }
            },
        );
    }

    fn prompt_for_ai_settings(window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            PromptLevel::Info,
            "Set up AI commit messages",
            Some("Choose a provider, test the connection, and select a model in Settings → AI."),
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
