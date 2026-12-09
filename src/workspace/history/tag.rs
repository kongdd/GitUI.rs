use gitui_rs::git::{Reference, Repository, history::TagAction};
use gpui::{Context, PromptLevel, Window, prelude::*};
use gpui_component::input::{Input, InputState};

use super::{Workspace, copy, input_dialog};

#[derive(Clone)]
pub(in crate::workspace) struct TagTarget {
    pub repo: Repository,
    pub tag: Reference,
}

impl Workspace {
    pub(in crate::workspace) fn tag_request(
        &mut self,
        target: TagTarget,
        action: TagAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tag_action_available(&target, &action) {
            return;
        }
        match &action {
            TagAction::Copy => copy(&target.tag.name, cx),
            TagAction::CreateBranch => {
                self.branch_from_tag(target, window, cx);
            }
            TagAction::Delete | TagAction::DeleteRemote(_) => {
                self.confirm_tag_deletion(target, action, window, cx);
            }
            _ => self.apply_tag(target, action, "", window, cx),
        }
    }

    fn tag_action_available(&self, target: &TagTarget, action: &TagAction) -> bool {
        !self.busy
            && (target.repo.is_local() || *action == TagAction::Copy)
            && (action.remote().is_none() || self.sync_available())
            && self.tree().is_some_and(|tree| tree.repo.same_location(&target.repo))
    }

    fn branch_from_tag(&mut self, target: TagTarget, window: &mut Window, cx: &mut Context<Self>) {
        let title = format!("Create Branch from Tag {}", target.tag.name);
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Branch name"));
        let state = input.clone();
        input_dialog(
            window,
            cx,
            (title, "Create"),
            move || Input::new(&input).aria_label("Branch name"),
            move |cx| state.read(cx).value(),
            move |this, value, window, cx| {
                this.apply_tag(target.clone(), TagAction::CreateBranch, value, window, cx);
            },
        );
    }

    fn confirm_tag_deletion(
        &mut self,
        target: TagTarget,
        action: TagAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = match action.remote() {
            Some(remote) => format!("Delete Tag {} from {remote}?", target.tag.name),
            None => format!("Delete Tag {}?", target.tag.name),
        };
        let detail = match action.remote() {
            Some(_) => "The local tag will be kept.",
            None => "Remote tags will not be changed.",
        };
        let answer =
            window.prompt(PromptLevel::Warning, &title, Some(detail), &["Cancel", "Delete"], cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await.ok() == Some(1) {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.apply_tag(target, action, "", window, cx);
                });
            }
        })
        .detach();
    }

    fn apply_tag(
        &mut self,
        target: TagTarget,
        action: TagAction,
        value: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tag_action_available(&target, &action) {
            return;
        }
        let status = match action {
            TagAction::Push(_) => Some("Tag pushed"),
            TagAction::DeleteRemote(_) => Some("Remote tag deleted"),
            _ => None,
        };
        let repo = target.repo.clone();
        let value = value.to_owned();
        let work = move || target.repo.act_on_tag(action, &target.tag, &value);
        if let Some(status) = status {
            self.run_command("git push", window, cx, work, move |this, (), _, _| {
                this.sync_status = Some(status)
            });
        } else {
            self.run_history(repo, window, cx, work);
        }
    }
}
