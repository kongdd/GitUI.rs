use std::sync::{Arc, LazyLock};

use gitui_rs::{
    ai::{AiSettings, Format, Language, Provider},
    git::CommitState,
};
use gpui::{Context, Image, WeakEntity, Window, div, img, prelude::*, px, rgb};
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
};

use super::{Workspace, row, svg_image};
use crate::workspace::ai::{Choice, DraftAction};

static SPARKLES: LazyLock<Arc<Image>> =
    LazyLock::new(|| svg_image(include_bytes!("../../../assets/icons/sparkles.svg")));

impl Workspace {
    pub(super) fn undo_ai_button(&self, cx: &Context<Self>) -> Button {
        Button::new("undo-ai-edit")
            .ghost()
            .xsmall()
            .label("Undo AI Edit")
            .disabled(self.busy)
            .on_click(cx.listener(|this, _, window, cx| this.restore_message(window, cx)))
    }

    pub(super) fn ai_failure(
        &self,
        error: String,
        retry: Option<DraftAction>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let text = div().flex_1().min_w_0().text_xs().text_color(rgb(0xa63131)).child(error);
        row().gap_1().child(text).when_some(retry, |row, retry| {
            row.child(Button::new("retry-ai").xsmall().label("Retry").disabled(self.busy).on_click(
                cx.listener(move |this, _, window, cx| this.draft_action(retry, window, cx)),
            ))
        })
    }

    pub(super) fn ai_button(&self, cx: &Context<Self>) -> impl IntoElement {
        let tab = self.tab().unwrap();
        let running = tab.ai_job.is_some();
        let has_text = !tab.message.read(cx).value().trim().is_empty();
        let label = if running {
            "Cancel AI Generation"
        } else if has_text {
            "Rewrite with AI (sends the draft and staged diff)"
        } else {
            "Generate Commit Message with AI"
        };
        let shortcut = if cfg!(target_os = "macos") { "⌘⇧G" } else { "Ctrl+Shift+G" };
        let model = &self.settings.ai.model;
        let tooltip = if model.is_empty() {
            "Set up AI commit messages".to_owned()
        } else {
            format!("{label} · {shortcut}\n{model} · Right-click for options")
        };
        let button = Button::new("generate-commit-message")
            .small()
            .ghost()
            .size(px(30.))
            .p_0()
            .when(running, |button| {
                button.child(div().size(px(12.)).rounded_sm().bg(rgb(0xb53131)))
            })
            .when(!running, |button| button.child(img(SPARKLES.clone()).size(px(22.))))
            .accessibility_label(label)
            .tooltip(tooltip)
            .disabled(self.busy && !running)
            .on_click(cx.listener(|this, _, window, cx| this.generate_message(window, cx)));
        let workspace = cx.weak_entity();
        div().id("ai-options").child(button).context_menu(move |menu, window, cx| {
            let Some(view) = workspace.upgrade() else { return menu };
            let this = view.read(cx);
            let Some(tab) = this.tab() else { return menu };
            let ready = matches!(tab.tree.catalog.status.commit_state(), CommitState::Ready(_));
            let actions = DraftAction::menu(
                ready && !this.busy && this.settings.ai.validate().is_ok(),
                !tab.message.read(cx).value().trim().is_empty(),
                tab.ai_job.is_some(),
                !this.busy && tab.can_restore_message(cx),
            );
            let ai = this.settings.ai.clone();
            let mut menu = menu.min_w(px(220.));
            for action in actions {
                menu = menu.item(action_item(&workspace, action));
            }
            if tab.ai_job.is_none() && ai.validate().is_ok() {
                menu = options(menu.separator(), &workspace, &ai, window, cx);
            }
            menu.separator().item(action_item(&workspace, DraftAction::Settings))
        })
    }
}

fn action_item(workspace: &WeakEntity<Workspace>, action: DraftAction) -> PopupMenuItem {
    let label = match action {
        DraftAction::Generate => "Generate from Staged Changes",
        DraftAction::Rewrite => "Rewrite Current Message",
        DraftAction::Cancel => "Cancel Generation",
        DraftAction::Restore => "Undo AI Edit",
        DraftAction::Settings => "AI Settings…",
    };
    let workspace = workspace.clone();
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        let _ = workspace.update(cx, |this, cx| this.draft_action(action, window, cx));
    })
}

fn options(
    mut menu: PopupMenu,
    workspace: &WeakEntity<Workspace>,
    ai: &AiSettings,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let providers = ai.profiles.keys().map(|url| {
        let name = match Provider::from_url(url) {
            Some(p) if p != Provider::CUSTOM => p.name,
            _ => url,
        };
        (name.to_owned(), *url == ai.api_url, Choice::Provider(url.clone()))
    });
    let models =
        ai.models().iter().map(|id| (id.clone(), *id == ai.model, Choice::Model(id.clone())));
    let languages = Language::ALL
        .iter()
        .map(|&l| (l.label().to_owned(), l == ai.language, Choice::Language(l)));
    let formats =
        Format::ALL.iter().map(|&f| (f.label().to_owned(), f == ai.format, Choice::Format(f)));
    for (label, choices) in [
        ("Provider", providers.collect::<Vec<_>>()),
        ("Model", models.collect()),
        ("Language", languages.collect()),
        ("Format", formats.collect()),
    ] {
        if choices.iter().all(|(_, selected, _)| *selected) {
            continue;
        }
        let label = match choices.iter().find(|(_, selected, _)| *selected) {
            Some((name, _, _)) => format!("{label}: {name}"),
            None => label.to_owned(),
        };
        let workspace = workspace.clone();
        menu = menu.submenu(label, window, cx, move |menu, _, _| {
            choices.iter().fold(menu.scrollable(true), |menu, (name, selected, choice)| {
                let workspace = workspace.clone();
                let choice = choice.clone();
                menu.item(PopupMenuItem::new(name.clone()).checked(*selected).on_click(
                    move |_, _, cx| {
                        let _ = workspace.update(cx, |this, cx| this.choose_ai(choice.clone(), cx));
                    },
                ))
            })
        });
    }
    menu
}
