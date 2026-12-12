use serde::{Deserialize, Serialize};

use super::{AiSettings, DEFAULT_COMMIT_PROMPT};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Language {
    #[default]
    Auto,
    Chinese,
    English,
}

impl Language {
    pub const ALL: &[Self] = &[Self::Auto, Self::Chinese, Self::English];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Chinese => "中文",
            Self::English => "English",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Format {
    #[default]
    Default,
    Conventional,
    Detailed,
}

impl Format {
    pub const ALL: &[Self] = &[Self::Default, Self::Conventional, Self::Detailed];

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Conventional => "Conventional Commits",
            Self::Detailed => "Subject + bullets",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Profile {
    model: String,
    models: Vec<String>,
    prompt: String,
    language: Language,
    format: Format,
}

impl AiSettings {
    pub(super) fn instructions(&self, prompt: &str) -> String {
        let language = match self.language {
            Language::Auto => "",
            Language::Chinese => "Write in Simplified Chinese.",
            Language::English => "Write in English.",
        };
        let prompt = prompt.trim();
        let format = match self.format {
            Format::Default if prompt.is_empty() => DEFAULT_COMMIT_PROMPT,
            Format::Default => "",
            Format::Conventional => {
                "Use Conventional Commits: type(scope): subject. Omit the scope if unnecessary."
            }
            Format::Detailed => {
                "Write a short subject, a blank line, then bullet points explaining the changes and their impact."
            }
        };
        [language, format, prompt]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn models(&self) -> &[String] {
        self.profiles.get(&self.api_url).map_or(&[], |profile| &profile.models)
    }

    pub fn remember(&mut self, models: Vec<String>) {
        if self.validate().is_err() {
            return;
        }
        let profile = self.profiles.entry(self.api_url.clone()).or_default();
        profile.model.clone_from(&self.model);
        profile.prompt.clone_from(&self.prompt);
        profile.language = self.language;
        profile.format = self.format;
        if !models.is_empty() || !profile.models.contains(&self.model) {
            profile.models = models;
        }
    }

    pub fn switch_provider(&mut self, url: &str) {
        if url == self.api_url {
            return;
        }
        self.api_url = url.to_owned();
        self.model.clear();
        if let Some(profile) = self.profiles.get(url) {
            self.model.clone_from(&profile.model);
            self.prompt.clone_from(&profile.prompt);
            self.language = profile.language;
            self.format = profile.format;
        }
    }

    pub fn forget(&mut self, url: &str) {
        self.profiles.remove(url);
        if url == self.api_url {
            self.model.clear();
        }
    }
}
