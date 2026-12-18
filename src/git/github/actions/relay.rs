//! Same-user bridge for macOS SSH sessions with a locked login keychain.
//! The desktop constructs the GraphQL query and returns only the CI summary.
use std::{
    fs::{self, DirBuilder},
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{DirBuilderExt, FileTypeExt, MetadataExt},
            net::{UnixListener, UnixStream},
        },
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result, ensure};

use super::{Gh, checks};
use crate::git::github::{gh_path, valid_name};

mod agent;
pub use agent::ARG;

// Leave time for the socket reply before the SSH client's 15-second deadline.
const GH_TIMEOUT: Duration = Duration::from_secs(12);

pub fn start() -> Result<()> {
    let home = std::env::home_dir().context("Missing home directory")?;
    let dir = home.join(".config/gitui/ssh-checks");
    DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    let meta = dir.symlink_metadata()?;
    ensure!(
        meta.is_dir() && meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0,
        "{} must be a private directory (mode 700)",
        dir.display()
    );
    let path = dir.join("socket");
    if agent::register(&home, &path)? {
        return Ok(());
    }
    // Without launchd, keep serving while the desktop is open.
    if let Ok(meta) = path.symlink_metadata() {
        ensure!(meta.file_type().is_socket(), "{} is not a socket", path.display());
        match UnixStream::connect(&path) {
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => fs::remove_file(&path)?,
            Err(e) => return Err(e.into()),
        }
    }
    run(UnixListener::bind(path)?, -1)
}

pub fn serve() -> Result<()> {
    // Stay warm across bursts: launchd throttles jobs that exit immediately.
    run(agent::listener()?, 60_000)
}

fn run(listener: UnixListener, idle_ms: i32) -> Result<()> {
    listener.set_nonblocking(true)?;
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| worker(&listener, idle_ms));
        }
    });
    Ok(())
}

fn worker(listener: &UnixListener, idle_ms: i32) {
    let mut fd = libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: the borrowed listener stays open and fd is a single pollfd.
    while unsafe { libc::poll(&mut fd, 1, idle_ms) } > 0 {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = respond(&mut stream, || gh_path().map(Gh::Local));
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => continue,
            Err(_) => break,
        }
    }
}

fn respond(stream: &mut UnixStream, gh: impl FnOnce() -> Result<Gh>) -> Result<()> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: the connected socket stays open and both output pointers are valid.
    let status = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
    ensure!(status == 0 && uid == unsafe { libc::geteuid() }, "Not the desktop user");

    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut line = String::new();
    BufReader::new(stream.take(256)).read_line(&mut line)?;
    let (slug, oid) = parse_request(&line)?;
    let result = gh().and_then(|gh| {
        checks::summary(&gh, &format!("https://github.com/{slug}"), oid, Some(GH_TIMEOUT))
    });
    match result {
        Ok(summary) => writeln!(stream, "gitui-ci:{}", serde_json::to_string(&summary)?)?,
        Err(_) => writeln!(stream, "error Darwin relay")?,
    }
    Ok(())
}

fn parse_request(line: &str) -> Result<(&str, &str)> {
    let (slug, oid) =
        line.strip_suffix('\n').and_then(|s| s.split_once(' ')).context("Invalid request")?;
    ensure!(
        slug.split_once('/').is_some_and(|(owner, name)| valid_name(owner) && valid_name(name)),
        "Invalid repository"
    );
    ensure!(oid.len() == 40 && oid.bytes().all(|b| b.is_ascii_hexdigit()), "Invalid commit");
    Ok((slug, oid))
}

#[cfg(test)]
#[path = "../../../../tests/github_actions/relay.rs"]
mod tests;
