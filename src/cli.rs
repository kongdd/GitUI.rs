//! Command-line arguments shared by the desktop app and the `gitui` CLI.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf, absolute},
    str::FromStr,
};

use anyhow::{Context, Result, bail};

use crate::git::ssh::{SshLocation, cli_address};

pub const USAGE: &str = "\
Usage: gitui [PATH | ADDRESS]...
  gitui                        open the current directory
  gitui './my repo'            open a local repository
  gitui mac:projects/app       open a remote repository
  gitui ssh://user@mac:2222/srv/repo
  gitui --focus-herdr PROJECT  focus the Herdr tab of a project (macOS)
  gitui --help                 show this help
  gitui --version              show the version";

pub enum Command {
    Help,
    Version,
    FocusHerdr(OsString),
    Open(Vec<Target>),
}

pub enum Target {
    Path(PathBuf),
    Ssh(String),
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command> {
    let mut args = args.into_iter();
    let mut targets = Vec::new();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => return Ok(Command::Help),
            Some("-V" | "--version") => return Ok(Command::Version),
            Some("--focus-herdr") => {
                let Some(project) = args.next() else {
                    bail!("Usage: gitui --focus-herdr <project>");
                };
                if !targets.is_empty() || args.next().is_some() {
                    bail!("Usage: gitui --focus-herdr <project>");
                }
                return Ok(Command::FocusHerdr(project));
            }
            Some(flag) if flag.len() > 1 && flag.starts_with('-') => {
                bail!("Unknown option: {flag}\n\n{USAGE}");
            }
            _ => {}
        }
        targets.push(target(&arg)?);
    }
    Ok(Command::Open(targets))
}

fn target(arg: &OsStr) -> Result<Target> {
    if let Some(address) = cli_address(arg) {
        SshLocation::from_str(&address)?;
        return Ok(Target::Ssh(address.into_owned()));
    }
    let path = absolute(Path::new(arg)).context("Could not resolve the current directory.")?;
    if !path.is_dir() {
        bail!("No such directory: {}", arg.to_string_lossy());
    }
    Ok(Target::Path(path))
}
