//! launchd owns the socket. Only an incoming request needs a GitUI process.
use std::{
    fs, io,
    os::{
        fd::FromRawFd,
        unix::{fs::MetadataExt, net::UnixListener},
    },
    path::Path,
    process::Command,
};

use anyhow::{Context, Result, ensure};

const LABEL: &str = "io.github.kongdd.gitui.checks";
const PROGRAM: &str = "/Applications/GitUI.app/Contents/MacOS/gitui-rs";
pub const ARG: &str = "--serve-ssh-checks";

pub(super) fn register(home: &Path, socket: &Path) -> Result<bool> {
    // Do not register development builds or apps running from a disk image.
    if std::env::current_exe()? != Path::new(PROGRAM) {
        return Ok(false);
    }
    let domain = format!("gui/{}", unsafe { libc::geteuid() });
    let service = format!("{domain}/{LABEL}");
    let agents = home.join("Library/LaunchAgents");
    let path = agents.join(format!("{LABEL}.plist"));
    let xml = plist(socket.to_str().context("Invalid socket path")?, &fs::metadata(PROGRAM)?);
    let changed = install(&path, &xml)?;
    let launchctl = || Command::new("/bin/launchctl");
    if launchctl().args(["print", &service]).output()?.status.success() {
        if !changed {
            return Ok(true);
        }
        ensure!(
            launchctl().args(["bootout", &service]).status()?.success(),
            "Cannot reload {LABEL}"
        );
    }
    let status = launchctl().args(["bootstrap", &domain]).arg(path).status()?;
    ensure!(status.success(), "Cannot register {LABEL}: {status}");
    Ok(true)
}

fn install(path: &Path, xml: &str) -> Result<bool> {
    if fs::read_to_string(path).as_deref().ok() == Some(xml) {
        return Ok(false);
    }
    let dir = path.parent().context("Missing LaunchAgents directory")?;
    fs::create_dir_all(dir)?;
    let file = tempfile::NamedTempFile::new_in(dir)?;
    fs::write(file.path(), xml)?;
    file.persist(path)?;
    Ok(true)
}

fn plist(socket: &str, executable: &fs::Metadata) -> String {
    let path = socket.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    // launchd can retain a stale code-signing requirement after replacing the binary.
    let (inode, secs, nanos) = (executable.ino(), executable.mtime(), executable.mtime_nsec());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!-- Executable: {inode}:{secs}:{nanos} -->
<plist version="1.0"><dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key><array><string>{PROGRAM}</string><string>{ARG}</string></array>
  <key>ProcessType</key><string>Background</string>
  <key>Sockets</key><dict><key>Checks</key><dict>
    <key>SockPathName</key><string>{path}</string>
    <key>SockPathMode</key><integer>384</integer>
  </dict></dict>
</dict></plist>
"#
    )
}

pub(super) fn listener() -> Result<UnixListener> {
    unsafe extern "C" {
        fn launch_activate_socket(
            name: *const libc::c_char,
            fds: *mut *mut i32,
            n: *mut usize,
        ) -> i32;
    }
    let mut fds = std::ptr::null_mut();
    let mut count = 0;
    // SAFETY: on success launchd gives us ownership of the descriptors and a malloc'd array.
    unsafe {
        let err = launch_activate_socket(c"Checks".as_ptr(), &mut fds, &mut count);
        if err != 0 {
            return Err(io::Error::from_raw_os_error(err).into());
        }
        let listener = (count == 1).then(|| UnixListener::from_raw_fd(*fds));
        libc::free(fds.cast());
        listener.context("Expected one launchd socket")
    }
}

#[cfg(test)]
#[path = "../../../../../tests/github_actions/agent.rs"]
mod tests;
