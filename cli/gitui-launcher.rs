//! `gitui` command: forwards local paths and SSH addresses to the GitUI desktop app.

use std::{
    env, io,
    process::{Command, Stdio},
};

use gitui_rs::cli::{self, Command as Cli, Target};

fn main() -> io::Result<()> {
    let mut args: Vec<_> = env::args_os().skip(1).collect();
    if args.is_empty() {
        args.push(env::current_dir()?.into_os_string());
    }
    let targets = match cli::parse(args) {
        Ok(Cli::Open(targets)) => targets,
        Ok(Cli::Help) => {
            println!("{}", cli::USAGE);
            return Ok(());
        }
        Ok(Cli::Version) => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        Ok(Cli::FocusHerdr(project)) => {
            return gitui_rs::repository_app::herdr::focus_target(&project)
                .map_err(io::Error::other);
        }
        #[cfg(not(target_os = "macos"))]
        Ok(Cli::FocusHerdr(_)) => fail("gitui --focus-herdr is available on macOS only."),
        Err(error) => fail(&format!("{error:#}")),
    };

    #[cfg(target_os = "macos")]
    if let Some(app) = macos_app()? {
        return open_app(&app, &targets);
    }
    spawn_gui(targets)
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(2);
}

fn spawn_gui(targets: Vec<Target>) -> io::Result<()> {
    let gui = env::current_exe()?.with_file_name(format!("gitui{}", env::consts::EXE_SUFFIX));
    // Keep the GUI from holding open pipes owned by the caller.
    Command::new(gui)
        .args(targets.into_iter().map(target_arg))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

fn target_arg(target: Target) -> std::ffi::OsString {
    match target {
        Target::Path(path) => path.into_os_string(),
        Target::Ssh(address) => address.into(),
    }
}

#[cfg(target_os = "macos")]
fn macos_app() -> io::Result<Option<std::path::PathBuf>> {
    if let Some(app) = env::var_os("GITUI_APP").filter(|app| !app.is_empty()) {
        return Ok(Some(app.into()));
    }
    let launcher = env::current_exe()?.canonicalize()?;
    let Some(bin) = launcher.parent() else { return Ok(None) };
    if !bin.ends_with("Contents/MacOS") {
        return Ok(None);
    }
    Ok(Some(bin.parent().and_then(|contents| contents.parent()).unwrap_or(bin).to_path_buf()))
}

#[cfg(target_os = "macos")]
fn open_app(app: &std::path::Path, targets: &[Target]) -> io::Result<()> {
    use gitui_rs::launcher_request;

    let home = env::home_dir().ok_or_else(|| io::Error::other("No user home directory"))?;
    let mut requests = Vec::new();
    let mut opened = Vec::new();
    for target in targets {
        match target {
            Target::Path(path) => opened.push(path.clone().into_os_string()),
            Target::Ssh(address) => {
                let (url, request) = launcher_request::create(&home, address)?;
                requests.push(request);
                opened.push(url.into());
            }
        }
    }
    // Launch Services can deliver requests to an already-running instance.
    let status = Command::new("open").arg("-a").arg(app).arg("--").args(opened).status()?;
    if !status.success() {
        return Err(io::Error::other(format!("open exited with {status}")));
    }
    // The desktop app may consume the requests after `open` returns.
    for request in &mut requests {
        request.disable_cleanup(true);
    }
    Ok(())
}
