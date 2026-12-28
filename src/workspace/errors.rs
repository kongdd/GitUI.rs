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

#[derive(Clone, Copy)]
pub(super) enum ErrorBanner {
    Workspace,
    Comparison,
    Refresh,
    Ci,
}

impl ErrorBanner {
    pub(super) const ALL: [Self; 4] = [Self::Workspace, Self::Comparison, Self::Refresh, Self::Ci];
}

impl Workspace {
    pub(super) fn error_message(&self, banner: ErrorBanner) -> Option<&str> {
        match banner {
            ErrorBanner::Workspace => self.error.as_deref(),
            ErrorBanner::Comparison => self.tab()?.comparison_error.as_deref(),
            ErrorBanner::Refresh => self.tab().and_then(|tab| {
                tab.refresh_error.as_deref().filter(|_| !tab.refresh_error_dismissed)
            }),
            ErrorBanner::Ci => self.tab()?.ci.issue(),
        }
    }

    pub(super) fn dismiss_error_banner(&mut self, banner: ErrorBanner, cx: &mut Context<Self>) {
        match banner {
            ErrorBanner::Workspace => self.error = None,
            ErrorBanner::Comparison => {
                if let Some(tab) = self.tab_mut() {
                    tab.comparison_error = None;
                }
            }
            ErrorBanner::Refresh => {
                if let Some(tab) = self.tab_mut() {
                    tab.refresh_error_dismissed = true;
                }
            }
            ErrorBanner::Ci => {
                if let Some(tab) = self.tab_mut() {
                    tab.ci.dismiss_issue();
                }
            }
        }
        cx.notify();
    }

    pub(super) fn dismiss_top_error_banner(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(banner) =
            ErrorBanner::ALL.into_iter().find(|&banner| self.error_message(banner).is_some())
        else {
            return false;
        };
        self.dismiss_error_banner(banner, cx);
        true
    }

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
