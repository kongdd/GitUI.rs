//! Opt-in, same-user bridge for macOS SSH sessions with a locked login keychain.
//! Only the desktop constructs the GraphQL query. Never forward arguments to gh.
use std::{
    collections::HashSet,
    fs::{self, DirBuilder},
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt},
        net::{UnixListener, UnixStream},
    },
    path::Path,
    process::Command,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use anyhow::{Context, Result, ensure};

use super::{Gh, checks};
use crate::git::github::{gh_path, valid_name};

pub fn start() -> Result<()> {
    let dir =
        std::env::home_dir().context("Missing home directory")?.join(".config/gitui/ssh-checks");
    let repos = dir.join("repos");
    DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    let meta = dir.symlink_metadata()?;
    ensure!(
        meta.is_dir() && meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0,
        "{} must be a private directory (mode 700)",
        dir.display()
    );
    let path = dir.join("socket");
    if let Ok(meta) = path.symlink_metadata() {
        ensure!(meta.file_type().is_socket(), "{} is not a socket", path.display());
        match UnixStream::connect(&path) {
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => fs::remove_file(&path)?,
            Err(e) => return Err(e.into()),
        }
    }
    let gh = gh_path()?;
    let listener = Arc::new(UnixListener::bind(path)?);
    let session = Arc::new(Mutex::new(HashSet::new()));
    for _ in 0..4 {
        let session = session.clone();
        let listener = listener.clone();
        let repos = repos.clone();
        let gh = Gh::Local(gh.clone());
        thread::spawn(move || {
            while let Ok((mut stream, _)) = listener.accept() {
                // Closing without a reply leaves the SSH session's normal gh path intact.
                let _ = respond(&mut stream, &repos, &gh, &session, confirm);
            }
        });
    }
    Ok(())
}

// Only an explicit request from the client can prompt the desktop user. Never pass
// the repository name as script source, and default to denial on timeout or error.
fn confirm(slug: &str) -> bool {
    const SCRIPT: &str = r#"on run argv
        set repo to item 1 of argv
        set msg to "Allow SSH sessions under your Mac account to read check counts and status for " & repo & " until GitUI quits?"
        set answer to display dialog msg with title "GitUI · GitHub Actions" buttons {"Cancel", "Allow"} default button "Cancel" cancel button "Cancel" giving up after 20
        return not (gave up of answer) and (button returned of answer is "Allow")
    end run"#;
    Command::new("/usr/bin/osascript")
        .args(["-e", SCRIPT, "--", slug])
        .output()
        .is_ok_and(|out| out.status.success() && out.stdout == b"true\n")
}

fn respond(
    stream: &mut UnixStream,
    repos: &Path,
    gh: &Gh,
    session: &Mutex<HashSet<String>>,
    confirm: impl FnOnce(&str) -> bool,
) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut line = String::new();
    BufReader::new(stream.take(256)).read_line(&mut line)?;
    let (slug, oid) =
        line.strip_suffix('\n').and_then(|s| s.split_once(' ')).context("Invalid request")?;
    ensure!(valid_slug(slug), "Invalid repository");
    let key = slug.to_ascii_lowercase();
    let configured = fs::read_to_string(repos).unwrap_or_default();
    if oid == "approve" {
        static PROMPT: Mutex<()> = Mutex::new(());
        let _prompt = PROMPT.try_lock().map_err(|_| anyhow::anyhow!("Approval in progress"))?;
        let approved = session.lock().unwrap().contains(&key) || confirm(slug);
        if approved {
            session.lock().unwrap().insert(key);
        }
        let answer = if approved { "approved" } else { "denied" };
        writeln!(stream, "{answer}")?;
        return Ok(());
    }
    ensure!(oid.len() == 40 && oid.bytes().all(|b| b.is_ascii_hexdigit()), "Invalid commit");
    ensure!(session.lock().unwrap().contains(&key) || allowed(&configured, slug), "Denied");
    let summary = checks::summary(gh, &format!("https://github.com/{slug}"), oid)?;
    writeln!(stream, "gitui-ci:{}", serde_json::to_string(&summary)?)?;
    Ok(())
}

fn valid_slug(slug: &str) -> bool {
    slug.split_once('/').is_some_and(|(owner, name)| valid_name(owner) && valid_name(name))
}

fn allowed(repos: &str, slug: &str) -> bool {
    repos.lines().any(|repo| repo.trim().eq_ignore_ascii_case(slug))
}

#[cfg(test)]
#[path = "../../../../tests/github_actions/relay.rs"]
mod tests;
