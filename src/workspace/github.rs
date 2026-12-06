use anyhow::bail;
use gitui_rs::{
    chrome::repo_name,
    git::{
        Repository,
        github::{GitHub, GitHubTarget, Visibility, valid_name},
    },
};
use gpui::{AppContext, Context, Entity, WeakEntity, Window, div, prelude::*, px};
use gpui_component::{
    Disableable, WindowExt,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
};

use super::Workspace;

enum GitHubAction {
    Open(String),
    Publish(GitHub),
}

impl Workspace {
    pub(super) fn github(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(tree) = self.tree() else { return };
        let repo = tree.repo.clone();
        let target = repo.clone();
        self.run(
            window,
            cx,
            move || match target.github_target()? {
                GitHubTarget::Open(url) => Ok(GitHubAction::Open(url)),
                GitHubTarget::Publish => Ok(GitHubAction::Publish(GitHub::discover()?)),
                GitHubTarget::Unavailable => bail!("No GitHub remote is configured."),
            },
            move |_, action, window, cx| match action {
                GitHubAction::Open(url) => cx.open_url(&url),
                GitHubAction::Publish(github) => PublishDialog::open(repo, github, window, cx),
            },
        );
    }
}

struct PublishDialog {
    workspace: WeakEntity<Workspace>,
    repo: Repository,
    github: GitHub,
    name: Entity<InputState>,
}

impl PublishDialog {
    fn open(repo: Repository, github: GitHub, window: &mut Window, cx: &mut Context<Workspace>) {
        let workspace = cx.weak_entity();
        let name = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .placeholder("Repository name")
                .default_value(repo_name(repo.root()).into_owned());
            input.select_all(window, cx);
            input
        });
        let body = cx.new(|cx: &mut Context<Self>| {
            cx.observe(&name, |_, _, cx| cx.notify()).detach();
            cx.subscribe_in(&name, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit(Visibility::Private, window, cx);
                }
            })
            .detach();
            Self {
                workspace,
                repo,
                github,
                name,
            }
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title("Publish to GitHub")
                .w(px(480.))
                .child(body.clone())
        });
    }

    fn submit(&self, visibility: Visibility, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        if !valid_name(&name) {
            return;
        }
        let (repo, github) = (self.repo.clone(), self.github.clone());
        let _ = self.workspace.update(cx, |workspace, cx| {
            if workspace.busy {
                return;
            }
            window.close_dialog(cx);
            workspace.run(
                window,
                cx,
                move || github.publish(&repo, &name, visibility),
                |_, url, _, cx| cx.open_url(&url),
            );
        });
    }
}

impl Render for PublishDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.name.read(cx).value();
        let valid = valid_name(name.trim());
        let slug = format!("{}/{}", self.github.owner(), name.trim());
        let options = [
            (
                "private",
                "Publish to a private repository",
                Visibility::Private,
            ),
            (
                "public",
                "Publish to a public repository",
                Visibility::Public,
            ),
        ];
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(Input::new(&self.name))
            .child(div().text_sm().text_ellipsis().child(slug))
            .children(options.map(|(id, label, visibility)| {
                Button::new(id)
                    .w_full()
                    .when(matches!(visibility, Visibility::Private), |button| {
                        button.primary()
                    })
                    .label(label)
                    .disabled(!valid)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.submit(visibility, window, cx);
                    }))
            }))
    }
}
