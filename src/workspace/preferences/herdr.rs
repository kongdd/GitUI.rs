use gitui_rs::repository_app::install_herdr_plugin;
use gpui::{Context, Div, div, prelude::*};
use gpui_component::{
    ActiveTheme, Disableable,
    button::{Button, ButtonVariants},
};

use super::Preferences;

#[derive(Default)]
pub(super) enum Installer {
    #[default]
    Ready,
    Installing,
    Finished(anyhow::Result<String>),
}

impl Installer {
    pub(super) fn form(&self, cx: &Context<Preferences>) -> Div {
        let busy = matches!(self, Self::Installing);
        let mut form = div()
            .flex()
            .flex_col()
            .items_start()
            .gap_3()
            .text_sm()
            .child(
                "Add GitUI to the tab bar, status bar and Changes panel, and “Copy Address” to the Agents menu. \
                 Herdr switches to a copy of your layout and keeps the original.",
            )
            .child(
                Button::new("install-herdr")
                    .primary()
                    .label(if busy { "Installing…" } else { "Install Herdr Plugin" })
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.install_herdr(cx))),
            );
        if let Self::Finished(result) = self {
            form = form.child(match result {
                Ok(message) => div().child(message.clone()),
                Err(error) => div().text_color(cx.theme().danger).child(error.to_string()),
            });
        }
        form
    }
}

impl Preferences {
    fn install_herdr(&mut self, cx: &mut Context<Self>) {
        if matches!(self.herdr, Installer::Installing) {
            return;
        }
        self.herdr = Installer::Installing;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async { install_herdr_plugin() }).await;
            let _ = this.update(cx, |this, cx| {
                this.herdr = Installer::Finished(result);
                cx.notify();
            });
        })
        .detach();
    }
}
