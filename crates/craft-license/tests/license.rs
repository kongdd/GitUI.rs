use std::fs;

use craft_license::{TrialRecord, check_startup, check_trial};

const INSTALLED_AT: u64 = 1_800_000_000;
const FOUR_WEEKS: u64 = 28 * 24 * 60 * 60;

#[test]
fn trial_expires_after_four_weeks() {
    assert!(check_trial(INSTALLED_AT, INSTALLED_AT).is_ok());
    assert!(check_trial(INSTALLED_AT, INSTALLED_AT + FOUR_WEEKS - 1).is_ok());
    assert!(check_trial(INSTALLED_AT, INSTALLED_AT + FOUR_WEEKS).is_err());
    assert!(check_trial(INSTALLED_AT, INSTALLED_AT + FOUR_WEEKS + 1).is_err());
}

#[test]
fn trial_rejects_invalid_dates() {
    assert!(check_trial(0, INSTALLED_AT).is_err());
    assert!(check_trial(INSTALLED_AT, INSTALLED_AT - 1).is_err());
}

#[test]
fn startup_registers_new_installation() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("app/trial");
    check_startup(TrialRecord::File(&path))?;
    assert!(fs::read_to_string(path)?.parse::<u64>()? > 0);
    Ok(())
}

#[test]
fn startup_does_not_reset_existing_record() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("trial");
    for contents in ["1", "invalid"] {
        fs::write(&path, contents)?;
        assert!(check_startup(TrialRecord::File(&path)).is_err());
        assert_eq!(fs::read_to_string(&path)?, contents);
    }
    Ok(())
}
