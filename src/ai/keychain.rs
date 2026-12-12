use anyhow::{Context, Result};
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use url::Url;

use super::{AiSettings, validate_key};

const SERVICE: &str = "io.github.kongdd.gitui.ai";
const ITEM_NOT_FOUND: i32 = -25300;

#[cfg(test)]
#[path = "../../tests/ai/keychain.rs"]
mod tests;

// Different paths on the same gateway can belong to unrelated providers.
fn account(url: &Url) -> &str {
    url.as_str()
}

pub(super) fn api_key(url: &Url) -> Result<Option<String>> {
    match get_generic_password(SERVICE, account(url)) {
        Ok(bytes) => Ok(Some(String::from_utf8(bytes)?)),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
        Err(error) => Err(error).context("Could not read the AI API key from Keychain"),
    }
}

impl AiSettings {
    pub fn save_key(&self, key: &str) -> Result<()> {
        validate_key(key)?;
        set_generic_password(SERVICE, account(&self.endpoint()?), key.as_bytes())
            .context("Could not save the AI API key to Keychain")
    }

    pub fn remove_key(&self) -> Result<()> {
        match delete_generic_password(SERVICE, account(&self.url()?)) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(error).context("Could not remove the AI API key from Keychain"),
        }
    }
}
