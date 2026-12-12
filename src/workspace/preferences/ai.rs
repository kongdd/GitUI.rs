use anyhow::{Result, ensure};
use gitui_rs::ai::{AiSettings, DEFAULT_COMMIT_PROMPT, Format, Language, Provider};
use gpui::{Context, Div, Entity, Stateful, Window, div, prelude::*};
use gpui_component::{
    ActiveTheme, Disableable, IconName, IndexPath, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    menu::{DropdownMenu, PopupMenuItem},
    select::{SearchableVec, Select, SelectEvent, SelectState},
};

use super::Preferences;
use crate::workspace::ai::AiJob;

#[cfg(all(test, target_os = "macos"))]
#[path = "../../../tests/workspace/ai.rs"]
mod tests;

enum Check<T> {
    Running { _job: AiJob },
    Finished(Result<T, String>),
}

type ModelList = SelectState<SearchableVec<String>>;

pub(super) struct AiPreferences {
    config: AiSettings,
    provider: Option<Provider>,
    connection: Option<Check<Vec<String>>>,
    sample: Option<Check<String>>,
    model_list: Option<Entity<ModelList>>,
    api_url: Entity<InputState>,
    model: Entity<InputState>,
    prompt: Entity<TextareaState>,
    #[cfg(target_os = "macos")]
    key: Entity<InputState>,
}

impl AiPreferences {
    pub(super) fn new(
        mut config: AiSettings,
        window: &mut Window,
        cx: &mut Context<Preferences>,
    ) -> Self {
        config.api_url = config.api_url.trim().to_owned();
        let provider = Provider::from_url(&config.api_url);
        // Keep legacy configurations restorable when leaving their provider for the first time.
        config.remember(Vec::new());
        let model_list = model_list(config.models().to_vec(), &config.model, window, cx);
        let api_url = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://api.openai.com/v1/chat/completions")
                .default_value(config.api_url.clone())
        });
        let model = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Model ID").default_value(config.model.clone())
        });
        let prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Example: Explain why the change was made.")
                .default_value(config.prompt.clone())
                .auto_grow(2, 5)
        });
        cx.subscribe_in(&api_url, window, |this, input, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                let url = input.read(cx).value();
                this.switch_ai_endpoint(url.trim(), window, cx);
            }
        })
        .detach();
        cx.subscribe(&model, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.ai.sample = None;
                cx.notify();
            }
        })
        .detach();
        #[cfg(target_os = "macos")]
        let key = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Blank uses the saved token");
            field.set_masked(true, window, cx);
            field
        });
        #[cfg(target_os = "macos")]
        cx.subscribe_in(&key, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                let ai = &mut this.ai;
                if ai.connection.take().is_some() && ai.model_list.is_some() {
                    ai.restore_cached_model_list(window, cx);
                }
                ai.sample = None;
                this.error = None;
                cx.notify();
            }
        })
        .detach();
        Self {
            config,
            provider,
            connection: None,
            sample: None,
            model_list,
            api_url,
            model,
            prompt,
            #[cfg(target_os = "macos")]
            key,
        }
    }

    #[cfg(target_os = "macos")]
    fn restore_cached_model_list(&mut self, window: &mut Window, cx: &mut Context<Preferences>) {
        let models = self.config.models();
        let selected = self
            .model_list
            .as_ref()
            .and_then(|list| list.read(cx).selected_value())
            .filter(|model| models.contains(model))
            .unwrap_or(&self.config.model)
            .clone();
        self.model_list = model_list(models.to_vec(), &selected, window, cx);
    }

    fn load_endpoint(
        &mut self,
        config: AiSettings,
        window: &mut Window,
        cx: &mut Context<Preferences>,
    ) {
        self.model_list = model_list(config.models().to_vec(), &config.model, window, cx);
        self.model.update(cx, |input, cx| input.set_value(config.model.clone(), window, cx));
        self.prompt.update(cx, |input, cx| input.set_value(config.prompt.clone(), window, cx));
        self.config = config;
        self.connection = None;
        self.sample = None;
        #[cfg(target_os = "macos")]
        self.key.update(cx, |input, cx| input.set_value("", window, cx));
    }

    fn settings(&self, cx: &Context<Preferences>) -> AiSettings {
        let model = match &self.model_list {
            Some(list) => list.read(cx).selected_value().cloned().unwrap_or_default(),
            None => self.model.read(cx).value().trim().to_owned(),
        };
        AiSettings {
            api_url: self.api_url.read(cx).value().trim().to_owned(),
            model,
            prompt: self.prompt.read(cx).value().trim().to_owned(),
            ..self.config.clone()
        }
    }

    fn token(&self, cx: &Context<Preferences>) -> String {
        #[cfg(target_os = "macos")]
        return self.key.read(cx).value().trim().to_owned();
        #[cfg(not(target_os = "macos"))]
        {
            let _ = cx;
            String::new()
        }
    }

    fn verified(&self) -> bool {
        matches!(self.connection, Some(Check::Finished(Ok(_))))
    }

    fn verified_models(&self) -> Vec<String> {
        match &self.connection {
            Some(Check::Finished(Ok(models))) => models.clone(),
            _ => Vec::new(),
        }
    }

    fn can_save(&self, cx: &Context<Preferences>) -> bool {
        let custom = self.provider == Some(Provider::CUSTOM);
        let verified =
            self.verified() || (custom && matches!(self.sample, Some(Check::Finished(Ok(_)))));
        self.provider.is_some()
            && self.api_url.read(cx).value().trim() == self.config.api_url
            && self.settings(cx).validate().is_ok()
            && (verified
                || (self.token(cx).is_empty() && (custom || self.config.validate().is_ok())))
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
                "Generation sends the staged diff. Rewriting also sends your draft with your permission.",
            ))
            .child(field("Provider").child(choice_menu(
                "ai-provider",
                "Select provider…",
                self.provider,
                Provider::ALL,
                |provider| provider.name,
                Preferences::select_provider,
                cx,
            )));
        form.when_some(self.provider, |form, provider| {
            form.child(self.provider_fields(provider, cx))
        })
        .child(self.commit_format(cx))
    }

    fn provider_fields(&self, provider: Provider, cx: &Context<Preferences>) -> Div {
        let form = div().flex().flex_col().gap_3().when(provider == Provider::CUSTOM, |form| {
            form.child(input_field("API URL (OpenAI-compatible)", &self.api_url))
        });
        #[cfg(target_os = "macos")]
        let form = form.child(input_field("API Token (stored in Keychain)", &self.key));
        #[cfg(not(target_os = "macos"))]
        let form = form.child(div().text_sm().child(if provider == Provider::CUSTOM {
            "Set GITUI_AI_API_KEY and bind it to this exact URL with GITUI_AI_API_URL.".to_owned()
        } else {
            format!("Token: set {}.", provider.token_env())
        }));
        let form = form.child(self.connection_form(cx));
        let form = match &self.model_list {
            Some(list) if self.verified() || self.token(cx).is_empty() => form.child(
                field("Model").child(
                    Select::new(list)
                        .placeholder("Choose an available model…")
                        .accessibility_label("Model"),
                ),
            ),
            Some(_) => form,
            None if provider == Provider::CUSTOM || !self.config.model.is_empty() => {
                form.child(input_field("Model", &self.model))
            }
            None => form,
        };
        form.when(provider == Provider::CUSTOM || self.can_save(cx), |form| {
            form.child(self.model_test_form(cx))
        })
    }

    fn commit_format(&self, cx: &Context<Preferences>) -> Div {
        let language = choice_menu(
            "ai-language",
            "Auto",
            Some(self.config.language),
            Language::ALL,
            Language::label,
            |this, language, _, cx| {
                this.ai.config.language = language;
                this.ai.sample = None;
                cx.notify();
            },
            cx,
        );
        let format = choice_menu(
            "ai-format",
            "Default",
            Some(self.config.format),
            Format::ALL,
            Format::label,
            |this, format, _, cx| {
                this.ai.config.format = format;
                this.ai.sample = None;
                cx.notify();
            },
            cx,
        );
        let label = "Custom instructions (optional)";
        field("Commit Message Format")
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(field("Language").child(language))
                    .child(field("Format").child(format)),
            )
            .child(div().text_color(cx.theme().muted_foreground).child(format!(
                "Default: {DEFAULT_COMMIT_PROMPT} Separate the subject and body with a blank line."
            )))
            .child(div().my_1().child(concat!(
                "feat(ai): List available models\n\n",
                "- Fetch models after verifying the token.\n",
                "- Show the cached list when returning to a configured provider."
            )))
            .child(field(label).child(Textarea::new(&self.prompt).aria_label(label)))
    }

    fn connection_form(&self, cx: &Context<Preferences>) -> Div {
        let busy = matches!(self.connection, Some(Check::Running { .. }));
        let form = div().flex().flex_col().gap_1().text_sm().child(
            Button::new("test-ai-connection")
                .small()
                .label(if busy { "Testing…" } else { "Test Connection" })
                .disabled(busy || self.config.api_url.is_empty())
                .on_click(cx.listener(|this, _, window, cx| this.test_connection(window, cx))),
        );
        match &self.connection {
            Some(Check::Finished(Ok(models))) => {
                form.child(if self.settings(cx).model.is_empty() {
                    "Previous model unavailable. Choose a new model.".to_owned()
                } else {
                    format!("Connected · {} models", models.len())
                })
            }
            Some(Check::Finished(Err(error))) => form
                .child(div().text_color(cx.theme().danger).child(error.clone()))
                .when(self.provider == Some(Provider::CUSTOM), |form| {
                    form.child("No model list? Enter a model ID and use Test Model instead.")
                }),
            _ => form,
        }
    }

    fn model_test_form(&self, cx: &Context<Preferences>) -> Div {
        let busy = matches!(self.sample, Some(Check::Running { .. }));
        let form = div().flex().flex_col().gap_1().text_sm()
            .child(Button::new("test-ai-model").small()
                .label(if busy { "Testing Model…" } else { "Test Model" })
                .disabled(busy || self.settings(cx).validate().is_err() || matches!(self.connection, Some(Check::Running { .. })))
                .on_click(cx.listener(|this, _, window, cx| this.test_ai_model(window, cx))))
            .child(div().text_color(cx.theme().muted_foreground).child(
                "Optional: preview the language and format with a simulated diff. No repository data or custom instructions are sent. Charges may apply.",
            ));
        match &self.sample {
            Some(Check::Finished(Ok(sample))) => {
                form.child(field("Sample commit message").child(sample.clone()))
            }
            Some(Check::Finished(Err(error))) => {
                form.child(div().text_color(cx.theme().danger).child(error.clone()))
            }
            _ => form,
        }
    }

    pub(super) fn footer(&self, enabled: bool, cx: &Context<Preferences>) -> Div {
        let footer = div().flex().justify_between();
        #[cfg(target_os = "macos")]
        let footer = footer.child(
            Button::new("remove-ai-key")
                .ghost()
                .label("Remove Saved Token")
                .disabled(!enabled || self.config.api_url.is_empty())
                .on_click(cx.listener(|this, _, window, cx| this.remove_ai_key(window, cx))),
        );
        footer.child(
            Button::new("save-ai-settings")
                .primary()
                .label("Save")
                .disabled(!enabled || !self.can_save(cx))
                .on_click(cx.listener(|this, _, window, cx| match this.save_ai(cx) {
                    Ok(()) => window.remove_window(),
                    Err(error) => {
                        this.error = Some(format!("{error:#}"));
                        cx.notify();
                    }
                })),
        )
    }
}

impl Preferences {
    fn select_provider(&mut self, provider: Provider, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai.provider == Some(provider) {
            return;
        }
        self.switch_ai_endpoint(provider.api_url, window, cx);
        self.ai.api_url.update(cx, |input, cx| input.set_value(provider.api_url, window, cx));
        self.ai.provider = Some(provider);
        self.error = None;
        cx.notify();
    }

    fn switch_ai_endpoint(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ai = &mut self.ai;
        if url == ai.config.api_url {
            return;
        }
        let mut config = ai.settings(cx);
        config.api_url.clone_from(&ai.config.api_url);
        // Do not carry model lists fetched with an unsaved token.
        let models = if ai.token(cx).is_empty() {
            ai.verified_models()
        } else {
            if !config.models().contains(&config.model) {
                config.model.clone_from(&ai.config.model);
            }
            Vec::new()
        };
        if !models.is_empty() || ai.config.validate().is_ok() {
            config.remember(models);
        }
        config.switch_provider(url);
        ai.load_endpoint(config, window, cx);
        self.error = None;
        cx.notify();
    }

    fn test_connection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.ai.settings(cx);
        let token = self.ai.token(cx);
        self.error = None;
        self.ai.sample = None;
        let job = AiJob::run(
            window,
            cx,
            move |cancel| settings.list_models(&token, &cancel),
            Self::finish_connection_test,
        );
        self.ai.connection = Some(Check::Running { _job: job });
        cx.notify();
    }

    fn finish_connection_test(
        &mut self,
        result: Result<Vec<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.ai.settings(cx).model;
        if let Ok(models) = &result {
            let selected = if current.is_empty() {
                models.first()
            } else {
                models.iter().find(|id| **id == current)
            };
            self.ai.model_list =
                model_list(models.clone(), selected.map_or("", String::as_str), window, cx);
            self.ai.sample = None;
        } else if self.ai.provider == Some(Provider::CUSTOM) && self.ai.model_list.take().is_some()
        {
            self.ai.model.update(cx, |input, cx| input.set_value(current, window, cx));
        }
        self.ai.connection = Some(Check::Finished(result.map_err(|error| format!("{error:#}"))));
        cx.notify();
    }

    fn test_ai_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.ai.settings(cx);
        let token = self.ai.token(cx);
        self.error = None;
        let job = AiJob::run(
            window,
            cx,
            move |cancel| settings.test_model(&token, &cancel),
            |this, result, _, cx| {
                this.ai.sample =
                    Some(Check::Finished(result.map_err(|error| format!("{error:#}"))));
                cx.notify();
            },
        );
        self.ai.sample = Some(Check::Running { _job: job });
        cx.notify();
    }

    fn save_ai(&mut self, cx: &mut Context<Self>) -> Result<()> {
        ensure!(self.ai.can_save(cx), "Test the connection first.");
        let mut ai = self.ai.settings(cx);
        ai.validate()?;
        #[cfg(target_os = "macos")]
        {
            let token = self.ai.token(cx);
            if !token.is_empty() {
                ai.save_key(&token)?;
            }
        }
        ai.remember(self.ai.verified_models());
        self.workspace.update(cx, |workspace, cx| {
            let mut settings = workspace.settings.clone();
            settings.ai = ai;
            workspace.store_preferences(settings, cx)
        })?
    }

    #[cfg(target_os = "macos")]
    fn remove_ai_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.ai.settings(cx);
        let result =
            settings.remove_key().and_then(|()| self.forget_ai_provider(settings, window, cx));
        self.error = result.err().map(|error| format!("{error:#}"));
        cx.notify();
    }

    #[cfg(target_os = "macos")]
    fn forget_ai_provider(
        &mut self,
        mut config: AiSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let url = config.api_url.clone();
        config.forget(&url);
        self.ai.load_endpoint(config, window, cx);
        self.workspace.update(cx, |workspace, cx| {
            let mut settings = workspace.settings.clone();
            settings.ai.forget(&url);
            workspace.store_preferences(settings, cx)
        })?
    }
}

fn model_list(
    mut models: Vec<String>,
    current: &str,
    window: &mut Window,
    cx: &mut Context<Preferences>,
) -> Option<Entity<ModelList>> {
    if models.is_empty() {
        return None;
    }
    if !current.is_empty() && !models.iter().any(|id| id == current) {
        models.insert(0, current.to_owned());
    }
    let index = models.iter().position(|id| id == current).map(IndexPath::new);
    let list = cx
        .new(|cx| SelectState::new(SearchableVec::new(models), index, window, cx).searchable(true));
    cx.subscribe(&list, |this, list, event, cx| {
        if this.ai.model_list.as_ref() == Some(&list) && matches!(event, SelectEvent::Confirm(_)) {
            this.ai.sample = None;
            cx.notify();
        }
    })
    .detach();
    Some(list)
}

fn choice_menu<T: Copy + Eq + 'static>(
    id: &'static str,
    placeholder: &'static str,
    selected: Option<T>,
    options: &'static [T],
    label: fn(T) -> &'static str,
    select: fn(&mut Preferences, T, &mut Window, &mut Context<Preferences>),
    cx: &Context<Preferences>,
) -> impl IntoElement {
    let preferences = cx.weak_entity();
    Button::new(id)
        .small()
        .label(selected.map_or(placeholder, label))
        .icon(IconName::ChevronDown)
        .dropdown_menu(move |menu, _, _| {
            options.iter().fold(menu, |menu, &option| {
                let preferences = preferences.clone();
                menu.item(
                    PopupMenuItem::new(label(option)).checked(selected == Some(option)).on_click(
                        move |_, window, cx| {
                            let _ =
                                preferences.update(cx, |this, cx| select(this, option, window, cx));
                        },
                    ),
                )
            })
        })
}

fn input_field(label: &'static str, state: &Entity<InputState>) -> Div {
    field(label).child(Input::new(state).aria_label(label))
}

fn field(label: &'static str) -> Div {
    div().flex().flex_col().gap_1().text_sm().child(label)
}
