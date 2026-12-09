use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, ensure};

mod record;

const TRIAL_SECONDS: u64 = 4 * 7 * 24 * 60 * 60;

/// A per-user record that survives replacement of the application.
pub enum TrialRecord<'a> {
    /// Use a path outside the installation directory.
    File(&'a Path),
    /// Use an application-specific service name in the user's Keychain.
    #[cfg(target_os = "macos")]
    Keychain(&'a str),
}

/// Register the first launch if needed, then check the offline trial.
pub fn check_startup(record: TrialRecord<'_>) -> Result<()> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).context("Invalid system clock.")?;
    let now = now.as_secs();
    ensure!(now > 0, "Invalid system clock.");
    let initial = now.to_string();
    let bytes = match record {
        TrialRecord::File(path) => record::load_file(path, initial.as_bytes()),
        #[cfg(target_os = "macos")]
        TrialRecord::Keychain(service) => record::load_keychain(service, initial.as_bytes()),
    }
    .context("Could not access the local trial record.")?;
    let installed_at = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|value| value.parse().ok())
        .context("The trial record is invalid.")?;
    check_trial(installed_at, now)
}

/// Check the four-week trial using Unix timestamps in seconds.
pub fn check_trial(installed_at: u64, now: u64) -> Result<()> {
    ensure!(installed_at > 0, "The trial record is invalid.");
    ensure!(now >= installed_at, "The system clock is earlier than the trial start.");
    ensure!(now - installed_at < TRIAL_SECONDS, "Your 4-week trial has expired.");
    Ok(())
}
