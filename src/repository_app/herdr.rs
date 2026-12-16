use std::{
    collections::HashMap,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, de::DeserializeOwned};

use super::macos::bundle_path;
use crate::git::{Repository, ssh};

const BUNDLE_ID: &str = "dev.herdr.app";
const OPEN: &str = "/usr/bin/open";

#[derive(Deserialize)]
struct Spaces {
    spaces: Vec<Space>,
}

#[derive(Deserialize)]
struct Space {
    name: String,
    machine: Option<String>,
    folder: Option<PathBuf>,
    tabs: Vec<Tab>,
}

#[derive(Deserialize)]
struct Tab {
    id: String,
    active: bool,
    terminals: Vec<Pane>,
}

#[derive(Deserialize)]
struct Pane {
    terminal: Option<String>,
}

#[derive(Deserialize)]
struct Terminals {
    terminals: Vec<Terminal>,
}

#[derive(Deserialize)]
struct Terminal {
    address: String,
    cwd: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Machines {
    machines: Vec<Machine>,
}

#[derive(Deserialize)]
struct Machine {
    name: String,
    target: Option<String>,
    via: bool,
}

pub fn focus(repo: &Repository) -> Result<()> {
    focus_folder(repo.root(), repo.ssh_host())
}

pub fn focus_target(target: &OsStr) -> Result<()> {
    if let Some(address) = ssh::cli_address(target) {
        let location: ssh::SshLocation = address.parse()?;
        return focus_folder(location.path(), Some(&location.host));
    }
    focus_folder(&Path::new(target).canonicalize()?, None)
}

fn focus_folder(root: &Path, host: Option<&ssh::Host>) -> Result<()> {
    ensure!(root.is_absolute(), "Herdr requires an absolute project path");
    let app = bundle_path(BUNDLE_ID).context("Herdr.app is not installed")?;
    let cli = app.join("Contents/MacOS/Herdr");
    let spaces = spaces(&cli)?;
    let hc = std::env::home_dir()
        .map(|home| home.join(".local/bin/hc"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("hc"));
    let machines = if let Some(host) = host {
        let host = host.to_string();
        let machines: Machines = json(&hc, &["machine", "ls", "--json"])?;
        let names = machine_names(machines, &host);
        ensure!(!names.is_empty(), "Herdr has no SSH machine for {host}");
        Some(names)
    } else {
        None
    };
    let terminals: Terminals = json(&hc, &["ls", "--json"])?;
    let tab = matching_tab(&spaces, &terminals, root, machines.as_deref())
        .with_context(|| format!("No Herdr tab for {}", root.display()))?;
    run(&cli, &["do", "tab.select", "--id", tab])?;
    run(Path::new(OPEN), &["-b", BUNDLE_ID])?;
    Ok(())
}

fn machine_names(machines: Machines, host: &str) -> Vec<String> {
    machines
        .machines
        .into_iter()
        .filter(|machine| !machine.via && machine.target.as_deref() == Some(host))
        .map(|machine| machine.name)
        .collect()
}

fn matching_tab<'a>(
    spaces: &'a Spaces,
    terminals: &Terminals,
    root: &Path,
    machines: Option<&[String]>,
) -> Option<&'a str> {
    let cwds: HashMap<_, _> = terminals
        .terminals
        .iter()
        .filter_map(|terminal| Some((terminal.address.as_str(), terminal.cwd.as_deref()?)))
        .collect();
    let cwds = &cwds;
    spaces
        .spaces
        .iter()
        .filter(|space| match (space.machine.as_ref(), machines) {
            (None, None) => true,
            (Some(machine), Some(machines)) => machines.contains(machine),
            _ => false,
        })
        .flat_map(|space| {
            let named = root.file_name().is_some_and(|name| name == space.name.as_str());
            space.tabs.iter().filter_map(move |tab| {
                // A pane in another space may have temporarily switched to this project.
                let rank = tab_rank(tab, space, root, cwds);
                (named || rank.is_some()).then_some(((named, rank, tab.active), tab.id.as_str()))
            })
        })
        .max_by_key(|(rank, _)| *rank)
        .map(|(_, id)| id)
}

fn tab_rank(tab: &Tab, space: &Space, root: &Path, cwds: &HashMap<&str, &Path>) -> Option<u8> {
    // A space's saved folder can lag behind where its terminals are actually working.
    tab.terminals
        .iter()
        .filter_map(|pane| pane.terminal.as_deref())
        .filter(|id| id.split_once('/').map(|(machine, _)| machine) == space.machine.as_deref())
        .filter_map(|id| cwds.get(id))
        .filter_map(|&cwd| {
            if cwd == root {
                Some(3)
            } else if cwd.starts_with(root) {
                Some(2)
            } else {
                None
            }
        })
        .max()
        .or_else(|| (space.folder.as_deref() == Some(root)).then_some(1))
}

fn spaces(cli: &Path) -> Result<Spaces> {
    if let Ok(spaces) = json(cli, &["ls"]) {
        return Ok(spaces);
    }
    run(Path::new(OPEN), &["-g", "-b", BUNDLE_ID])?;
    for _ in 0..20 {
        thread::sleep(Duration::from_millis(150));
        if let Ok(spaces) = json(cli, &["ls"]) {
            return Ok(spaces);
        }
    }
    json(cli, &["ls"])
}

fn json<T: DeserializeOwned>(program: &Path, args: &[&str]) -> Result<T> {
    serde_json::from_slice(&run(program, args)?)
        .with_context(|| format!("Invalid response from {} {}", program.display(), args.join(" ")))
}

fn run(program: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("Could not run {}", program.display()))?;
    ensure!(output.status.success(), "{}: {}", program.display(), output_error(&output));
    Ok(output.stdout)
}

fn output_error(output: &std::process::Output) -> String {
    let message = String::from_utf8_lossy(if output.stderr.is_empty() {
        &output.stdout
    } else {
        &output.stderr
    });
    if message.trim().is_empty() { output.status.to_string() } else { message.trim().into() }
}

#[cfg(test)]
#[path = "../../tests/repository_app/herdr.rs"]
mod tests;
