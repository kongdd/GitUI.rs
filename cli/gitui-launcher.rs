//! Forwards local paths and SSH addresses to the GitUI desktop app.
//!
//! ```sh
//! gitui                             # Open the current directory
//! gitui './my repo'                 # Open a local repository
//! gitui 'mac:/srv/repo'             # Open a remote repository
//! gitui 'ssh://user@mac:2222/srv/repo'
//! gitui --focus-herdr /path/to/repo  # Select a matching Herdr tab on macOS
//! ```

use std::{
    env, io,
    process::{Command, Stdio},
};

#[cfg(target_os = "macos")]
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

fn main() -> io::Result<()> {
    let launcher = env::current_exe()?;
    let mut args: Vec<_> = env::args_os().skip(1).collect();
    #[cfg(target_os = "macos")]
    if args.first().is_some_and(|arg| arg == "--focus-herdr") {
        let [_, target] = args.as_slice() else {
            return Err(io::Error::other("Usage: gitui --focus-herdr <project>"));
        };
        return gitui_rs::repository_app::herdr::focus_target(target).map_err(io::Error::other);
    }
    if args.is_empty() {
        args.push(env::current_dir()?.into_os_string());
    }

    #[cfg(target_os = "macos")]
    let launcher = launcher.canonicalize()?;
    #[cfg(target_os = "macos")]
    if let Some(app) = macos_app(&launcher) {
        return open_app(&app, args);
    }

    let gui = launcher.with_file_name(format!("gitui{}", env::consts::EXE_SUFFIX));
    // Keep the GUI from holding open pipes owned by the launcher's caller.
    Command::new(gui)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn macos_app(launcher: &Path) -> Option<PathBuf> {
    if let Some(app) = env::var_os("GITUI_APP").filter(|app| !app.is_empty()) {
        return Some(app.into());
    }
    let bin = launcher.parent()?;
    if !bin.ends_with("Contents/MacOS") {
        return None;
    }
    let app = bin.parent()?.parent()?;
    (app.extension()? == "app").then(|| app.to_path_buf())
}

#[cfg(target_os = "macos")]
fn open_app(app: &Path, args: Vec<OsString>) -> io::Result<()> {
    use gitui_rs::{git::ssh::cli_address, launcher_request};

    let cwd = env::current_dir()?;
    let mut requests = Vec::new();
    let mut targets = Vec::new();
    for arg in args {
        if let Some(address) = cli_address(&arg) {
            let home = env::home_dir().ok_or_else(|| io::Error::other("No user home directory"))?;
            let (url, request) = launcher_request::create(&home, &address)?;
            requests.push(request);
            targets.push(url.into());
        } else {
            targets.push(cwd.join(arg).into_os_string());
        }
    }
    // Launch Services can deliver requests to an already-running instance.
    let status = Command::new("open").arg("-a").arg(app).arg("--").args(targets).status()?;
    if !status.success() {
        return Err(io::Error::other(format!("open exited with {status}")));
    }
    // The desktop app may consume the requests after `open` returns.
    for request in &mut requests {
        request.disable_cleanup(true);
    }
    Ok(())
}
