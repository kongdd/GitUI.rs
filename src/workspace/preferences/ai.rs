use anyhow::Result;
use gitui_rs::ai::{AiSettings, DEFAULT_COMMIT_PROMPT};
use gpui::{Context, Div, Entity, Stateful, Window, div, prelude::*};
use gpui_component::{
    ActiveTheme, Disableable,
    button::{Button, ButtonVariants},
    input::{Input, InputState, Textarea, TextareaState},
};

use super::Preferences;

pub(super) struct AiPreferences {
    api_url: Entity<InputState>,
    model: Entity<InputState>,
    prompt: Entity<TextareaState>,
    #[cfg(target_os = "macos")]
    key: Entity<InputState>,
}

impl AiPreferences {
    pub(super) fn new(
        settings: AiSettings,
        window: &mut Window,
        cx: &mut Context<Preferences>,
    ) -> Self {
        let api_url = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://api.openai.com/v1/chat/completions")
                .default_value(settings.api_url)
        });
        let model = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Model ID").default_value(settings.model)
        });
        let prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(DEFAULT_COMMIT_PROMPT)
                .default_value(settings.prompt)
                .auto_grow(2, 5)
        });
        #[cfg(target_os = "macos")]
        let key = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Blank keeps the saved key");
            field.set_masked(true, window, cx);
            field
        });
        Self {
            api_url,
            model,
            prompt,
            #[cfg(target_os = "macos")]
            key,
        }
    }

    fn settings(&self, cx: &Context<Preferences>) -> AiSettings {
        AiSettings {
            api_url: self.api_url.read(cx).value().trim().to_owned(),
            model: self.model.read(cx).value().trim().to_owned(),
            prompt: self.prompt.read(cx).value().trim().to_owned(),
        }
    }

    pub(super) fn form(&self, cx: &Context<Preferences>) -> Stateful<Div> {
        let form = div()
            .id("ai-settings")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_3()
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(
                "Only staged changes are sent to this service when you generate a commit message.",
            ))
            .child(input_field("API URL (OpenAI-compatible)", &self.api_url))
            .child(input_field("Model", &self.model));
        #[cfg(target_os = "macos")]
        let form = form.child(input_field("API Key (optional, stored in Keychain)", &self.key));
        #[cfg(not(target_os = "macos"))]
        let form = form.child(div().text_sm().child("Optional key: set GITUI_AI_API_KEY."));
        let label = "Commit Message Prompt (optional)";
        form.child(field(label).child(Textarea::new(&self.prompt).aria_label(label)))
    }

    pub(super) fn footer(&self, enabled: bool, cx: &Context<Preferences>) -> Div {
        let footer = div().flex().justify_between();
        #[cfg(target_os = "macos")]
        let footer = footer.child(
            Button::new("remove-ai-key")
                .ghost()
                .label("Remove Saved Key")
                .disabled(!enabled)
                .on_click(cx.listener(|this, _, window, cx| this.remove_ai_key(window, cx))),
        );
        footer.child(
            Button::new("save-ai-settings").primary().label("Save").disabled(!enabled).on_click(
                cx.listener(|this, _, window, cx| match this.save_ai(cx) {
                    Ok(()) => window.remove_window(),
                    Err(error) => {
                        this.error = Some(format!("{error:#}"));
                        cx.notify();
                    }
                }),
            ),
        )
    }
}

impl Preferences {
    fn save_ai(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let ai = self.ai.settings(cx);
        ai.validate()?;
        #[cfg(target_os = "macos")]
        {
            let value = self.ai.key.read(cx).value();
            if !value.trim().is_empty() {
                ai.save_key(value.trim())?;
            }
        }
        self.workspace.update(cx, |workspace, cx| {
            let mut settings = workspace.settings.clone();
            settings.ai = ai;
            workspace.store_preferences(settings, cx)
        })?
    }

    #[cfg(target_os = "macos")]
    fn remove_ai_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.ai.settings(cx).remove_key();
        if result.is_ok() {
            self.ai.key.update(cx, |state, cx| state.set_value("", window, cx));
        }
        self.error = result.err().map(|error| format!("{error:#}"));
        cx.notify();
    }
}

fn input_field(label: &'static str, state: &Entity<InputState>) -> Div {
    field(label).child(Input::new(state).aria_label(label))
}

fn field(label: &'static str) -> Div {
    div().flex().flex_col().gap_1().text_sm().child(label)
}
