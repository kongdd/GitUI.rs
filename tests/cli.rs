use std::ffi::OsString;

use gitui_rs::cli::{self, Command, Target};

fn parse(args: &[&str]) -> Result<Command, String> {
    cli::parse(args.iter().map(OsString::from)).map_err(|error| format!("{error:#}"))
}

#[test]
fn reports_help_version_and_unknown_options() {
    assert!(matches!(parse(&["--help"]), Ok(Command::Help)));
    assert!(matches!(parse(&["-h"]), Ok(Command::Help)));
    assert!(matches!(parse(&["--version"]), Ok(Command::Version)));
    let error = parse(&["--nope"]).err().unwrap();
    assert!(error.starts_with("Unknown option: --nope"), "{error}");
}

#[test]
fn focus_herdr_takes_exactly_one_project() {
    assert!(matches!(parse(&["--focus-herdr", "app"]), Ok(Command::FocusHerdr(_))));
    for args in
        [&["--focus-herdr"][..], &["--focus-herdr", "a", "b"], &[".", "--focus-herdr", "app"]]
    {
        let error = parse(args).err().unwrap();
        assert!(error.starts_with("Usage: gitui --focus-herdr"), "{error}");
    }
}

#[test]
fn opens_existing_directories_and_validated_ssh_addresses() {
    let dir = std::env::temp_dir();
    let dir = dir.to_str().unwrap();
    let Ok(Command::Open(targets)) = parse(&[dir, "mac:projects/app"]) else {
        panic!("expected open targets");
    };
    let [Target::Path(path), Target::Ssh(address)] = targets.as_slice() else {
        panic!("expected one path and one ssh address");
    };
    assert_eq!(path, &std::path::absolute(dir).unwrap());
    assert_eq!(address, "ssh://mac:~/projects/app");
}

#[test]
fn rejects_missing_directories_and_invalid_ssh_addresses() {
    let missing = parse(&["definitely-missing-repo"]).err().unwrap();
    assert!(missing.starts_with("No such directory:"), "{missing}");
    for address in ["ssh://dev@host:0/work", "ssh://dev@host:99999/work"] {
        let error = parse(&[address]).err().unwrap();
        assert!(error.contains("SSH"), "{error}");
    }
}

#[test]
fn no_arguments_request_session_restore_only() {
    assert!(matches!(parse(&[]), Ok(Command::Open(targets)) if targets.is_empty()));
}
