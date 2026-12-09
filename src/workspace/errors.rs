use chrono::{DateTime, Local};
use std::sync::Arc;

use gitui_rs::git::{SyncAction, SyncTargets};
use gpui::{Context, EntityId, Window};

use super::Workspace;

pub(super) enum Command {
    Sync(SyncAction, Arc<SyncTargets>),
    Other(&'static str),
}

impl Command {
    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::Sync(SyncAction::Fetch, _) => "git fetch --all",
            Self::Sync(SyncAction::Pull, _) => "git pull --ff-only",
            Self::Sync(SyncAction::Push, _) => "git push",
            Self::Sync(SyncAction::ForcePush, _) => "git push --force",
            Self::Sync(SyncAction::ForcePushWithLease, _) => "git push --force-with-lease",
            Self::Sync(SyncAction::PushNoVerify, _) => "git push --no-verify",
            Self::Other(name) => name,
        }
    }
}

pub(super) struct Failure {
    pub command: Command,
    pub output: String,
    pub date: DateTime<Local>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ErrorPanel {
    Live,
    History(usize),
}

impl Workspace {
    pub(super) fn command_failed(
        &mut self,
        tab_id: EntityId,
        command: Command,
        error: anyhow::Error,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self.tab().is_some_and(|tab| tab.message.entity_id() == tab_id);
        let Some(tab) = self.tab_by_id(tab_id) else { return };
        tab.failures.push_front(Failure {
            command,
            output: format!("{error:#}"),
            date: Local::now(),
        });
        tab.failures.truncate(100);
        if active {
            self.show_error_panel(Some(ErrorPanel::Live), window, cx);
        }
    }

    pub(super) fn show_error_panel(
        &mut self,
        panel: Option<ErrorPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error_panel = panel;
        if panel.is_some() {
            self.error_focus.focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }
}
