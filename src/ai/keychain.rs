use std::{
    io::Write as _,
    process::{Command, Output, Stdio},
};

use anyhow::{Context, Result, ensure};
use url::Url;

use super::{AiSettings, validate_key};

const SERVICE: &str = "io.github.kongdd.gitui.ai";
const SECURITY: &str = "/usr/bin/security";
const ITEM_NOT_FOUND: i32 = 44;

#[cfg(test)]
#[path = "../../tests/ai/keychain.rs"]
mod tests;

// Different paths on the same gateway can belong to unrelated providers.
fn account(url: &Url) -> &str {
    url.as_str()
}

/// Items are owned by Apple's `security` tool, whose identity never changes.
/// Self-signed app builds get a new cdhash on every release, so an item owned
/// by the app asks for the password again after each update.
fn security(args: &[&str], stdin: Option<&str>) -> Result<Output> {
    let mut child = Command::new(SECURITY)
        .args(args)
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Could not run security")?;
    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        pipe.write_all(text.as_bytes())?;
    }
    child.wait_with_output().context("Could not run security")
}

fn check(output: Output, action: &str) -> Result<Output> {
    ensure!(
        output.status.success(),
        "Could not {action} the AI API key in Keychain: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(output)
}

// The key goes through stdin, not argv, so `ps` never shows it.
fn add_command(url: &Url, key: &str) -> String {
    let hex: String = key.bytes().map(|byte| format!("{byte:02x}")).collect();
    format!("add-generic-password -U -s {SERVICE} -a \"{}\" -X {hex}\n", account(url))
}

pub(super) fn api_key(url: &Url) -> Result<Option<String>> {
    let args = ["find-generic-password", "-s", SERVICE, "-a", account(url), "-w"];
    let output = security(&args, None)?;
    if output.status.code() == Some(ITEM_NOT_FOUND) {
        return Ok(None);
    }
    let output = check(output, "read")?;
    Ok(Some(String::from_utf8(output.stdout)?.trim_end().to_owned()))
}

impl AiSettings {
    pub fn save_key(&self, key: &str) -> Result<()> {
        validate_key(key)?;
        check(security(&["-i"], Some(&add_command(&self.endpoint()?, key)))?, "save")?;
        Ok(())
    }

    pub fn remove_key(&self) -> Result<()> {
        let url = self.url()?;
        let args = ["delete-generic-password", "-s", SERVICE, "-a", account(&url)];
        let output = security(&args, None)?;
        if output.status.code() == Some(ITEM_NOT_FOUND) {
            return Ok(());
        }
        check(output, "remove")?;
        Ok(())
    }
}
