use std::{borrow::Cow, ffi::OsStr, path::Path, process::Command};

/// Keep canonical paths for filesystem access, but give Git, editors and users
/// ordinary drive and UNC paths rather than Windows verbatim prefixes.
pub fn external_path(path: &Path) -> Cow<'_, Path> {
    #[cfg(windows)]
    {
        use std::{
            ffi::OsString,
            path::{Component, PathBuf, Prefix},
        };

        let mut parts = path.components();
        let Some(Component::Prefix(prefix)) = parts.next() else { return Cow::Borrowed(path) };
        let mut normal = match prefix.kind() {
            Prefix::VerbatimDisk(drive) => PathBuf::from(format!("{}:\\", char::from(drive))),
            Prefix::VerbatimUNC(server, share) => {
                let mut unc = OsString::from(r"\\");
                unc.push(server);
                PathBuf::from(unc).join(share)
            }
            _ => return Cow::Borrowed(path),
        };
        normal.extend(parts.filter(|part| *part != Component::RootDir));
        Cow::Owned(normal)
    }
    #[cfg(not(windows))]
    Cow::Borrowed(path)
}

pub(crate) fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;

        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

        // Git and its helpers run in the background without flashing a console.
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    command.env("PATH", tool_path());
    command
}

/// Finder-launched apps do not inherit the user's shell PATH, so git hooks
/// would not find cargo and other tools.
#[cfg(not(windows))]
pub(crate) fn tool_path() -> &'static OsStr {
    use std::{ffi::OsString, sync::OnceLock};

    static PATH: OnceLock<OsString> = OnceLock::new();
    PATH.get_or_init(|| {
        let app = std::env::var_os("PATH").unwrap_or_default();
        let home = std::env::home_dir();
        let shell = shell_path(home.as_deref());
        join_tool_path(&[shell.as_deref().unwrap_or_default(), &app], home.as_deref())
    })
}

/// Login shells own the user's real PATH (Homebrew, rustup, asdf and so on).
#[cfg(not(windows))]
fn shell_path(home: Option<&Path>) -> Option<std::ffi::OsString> {
    use std::{ffi::OsString, io::Read, process::Stdio, sync::mpsc, thread, time::Duration};

    const MARK: &str = "__GITUI_PATH__";
    let shell = std::env::var_os("SHELL")
        .filter(|shell| Path::new(shell).is_absolute() && Path::new(shell).is_file())
        .or_else(account_shell)?;
    let script = format!(r#"printf '\n%s%s%s\n' "{MARK}" "$PATH" "{MARK}""#);
    let mut child = Command::new(&shell)
        .args(["-ilc", &script])
        .env("SHELL", &shell)
        .envs(home.map(|home| ("HOME", home)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut output = String::new();
        let _ = stdout.read_to_string(&mut output);
        let _ = sender.send(output);
    });
    let output = receiver.recv_timeout(Duration::from_secs(2)).ok();
    let _ = child.kill();
    let _ = child.wait();
    marked_path(&output?).map(OsString::from)
}

// Launch agents and desktop sessions may have no SHELL in their environment.
#[cfg(unix)]
fn account_shell() -> Option<std::ffi::OsString> {
    use std::{ffi::CStr, mem::MaybeUninit, os::unix::ffi::OsStrExt, ptr};

    let mut pwd = MaybeUninit::<libc::passwd>::uninit();
    let mut buffer = [0; 16 * 1024];
    let mut entry = ptr::null_mut();
    // SAFETY: All output pointers refer to writable storage for the duration of the call.
    let status = unsafe {
        libc::getpwuid_r(
            libc::geteuid(),
            pwd.as_mut_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut entry,
        )
    };
    if status != 0 || entry.is_null() {
        return None;
    }
    // SAFETY: A successful lookup initialized entry and any non-null pw_shell string.
    let shell = unsafe { (*entry).pw_shell };
    if shell.is_null() {
        return None;
    }
    // SAFETY: The shell string is NUL-terminated and its buffer is still alive.
    let shell = OsStr::from_bytes(unsafe { CStr::from_ptr(shell) }.to_bytes());
    Path::new(shell).is_absolute().then(|| shell.to_os_string())
}

#[cfg(not(windows))]
fn marked_path(output: &str) -> Option<String> {
    const MARK: &str = "__GITUI_PATH__";
    let (_, rest) = output.split_once(MARK)?;
    let (path, _) = rest.split_once(MARK)?;
    Some(path.trim().to_owned()).filter(|path| !path.is_empty())
}

#[cfg(not(windows))]
fn join_tool_path(sources: &[&OsStr], home: Option<&Path>) -> std::ffi::OsString {
    use std::{ffi::OsString, path::PathBuf};

    const FALLBACK_DIRS: [&str; 5] =
        ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin", "/usr/bin", "/bin"];
    const HOME_DIRS: [&str; 2] = [".cargo/bin", ".local/bin"];

    let mut paths: Vec<PathBuf> = Vec::new();
    let fallback = FALLBACK_DIRS
        .iter()
        .map(PathBuf::from)
        .chain(home.into_iter().flat_map(|home| HOME_DIRS.map(|dir| home.join(dir))));
    for path in sources
        .iter()
        .filter(|source| !source.is_empty())
        .flat_map(|source| std::env::split_paths(source))
        .chain(fallback)
    {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    std::env::join_paths(paths).unwrap_or_else(|_| OsString::default())
}

#[cfg(all(test, not(windows)))]
mod tests {
    use std::ffi::OsStr;

    #[test]
    fn marked_path_survives_shell_noise() {
        let output = "welcome\n__GITUI_PATH__/usr/bin:/bin__GITUI_PATH__\n";
        assert_eq!(super::marked_path(output).as_deref(), Some("/usr/bin:/bin"));
        assert_eq!(super::marked_path("__GITUI_PATH____GITUI_PATH__"), None);
        assert_eq!(super::marked_path("no marker"), None);
    }

    #[test]
    fn join_tool_path_merges_and_dedups() {
        let home = std::path::Path::new("/Users/demo");
        let shell = OsStr::new("/opt/homebrew/bin:/usr/bin");
        let app = OsStr::new("/usr/bin:/bin");
        let path = super::join_tool_path(&[shell, app], Some(home));
        let dirs: Vec<_> = path.to_string_lossy().split(':').map(str::to_owned).collect();
        assert_eq!(
            dirs,
            [
                "/opt/homebrew/bin",
                "/usr/bin",
                "/bin",
                "/usr/local/bin",
                "/opt/local/bin",
                "/Users/demo/.cargo/bin",
                "/Users/demo/.local/bin",
            ]
        );
    }
}
