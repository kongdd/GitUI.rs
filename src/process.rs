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
    let command = Command::new(program);
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt as _;

        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

        // Git and its helpers run in the background without flashing a console.
        let mut command = command;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    };
    command
}
