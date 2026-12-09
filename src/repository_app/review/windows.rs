use std::{
    env,
    ffi::OsString,
    fs,
    path::{Component, Path, PathBuf, Prefix},
    process::Command,
};

use anyhow::Result;

use super::ReviewEditor;
use crate::process::command;

impl ReviewEditor {
    pub(super) fn installations(self) -> Result<Vec<PathBuf>> {
        let name = match self {
            Self::VsCode => "Microsoft VS Code",
            Self::Zed => "Zed",
        };
        let user = env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Programs"));
        let system = ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"]
            .into_iter()
            .filter_map(env::var_os)
            .map(PathBuf::from);
        let mut roots: Vec<_> = user.into_iter().chain(system).map(|dir| dir.join(name)).collect();
        if let Some(path) = env::var_os("PATH") {
            for dir in env::split_paths(&path).filter(|p| p.is_absolute()) {
                if dir.file_name().is_some_and(|name| name.eq_ignore_ascii_case("bin")) {
                    roots.extend(dir.parent().map(Path::to_owned));
                }
                roots.push(dir);
            }
        }
        Ok(roots)
    }

    pub(super) fn cli_commands(self, dir: &Path) -> Option<[Command; 2]> {
        let exe = dir.join(match self {
            Self::VsCode => "Code.exe",
            // Only accept the installed CLI/GUI pair, not an arbitrary zed.exe on PATH.
            Self::Zed if dir.join("Zed.exe").is_file() => "bin/zed.exe",
            Self::Zed => return None,
        });
        if !exe.is_file() {
            return None;
        }
        let mut commands = [(); 2].map(|_| {
            let mut cmd = command(&exe);
            cmd.current_dir(dir);
            cmd
        });
        if self == Self::VsCode {
            let script = vscode_script(dir)?;
            for cmd in &mut commands {
                cmd.env_remove("VSCODE_DEV").env("ELECTRON_RUN_AS_NODE", "1").arg(&script);
            }
        }
        Some(commands)
    }
}

fn vscode_script(dir: &Path) -> Option<PathBuf> {
    // Updates can leave multiple commit folders. Read the active one from the vendor's shim;
    // never execute the batch file or interpolate repository paths into it.
    let shim = fs::read_to_string(dir.join("bin/code.cmd")).unwrap_or_default();
    let commit = shim.split('"').find_map(|arg| {
        let hash = arg.strip_prefix(r"%~dp0..\")?.strip_suffix(r"\resources\app\out\cli.js")?;
        (hash.len() == 10 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then_some(hash)
    });
    let script = dir.join(commit.unwrap_or("")).join("resources/app/out/cli.js");
    script.is_file().then_some(script)
}

pub(super) fn editor_path(path: PathBuf) -> PathBuf {
    // VS Code's --goto parser accepts C:\file:line, not \\?\C:\file:line.
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else { return path };
    let mut normal = match prefix.kind() {
        Prefix::VerbatimDisk(drive) => PathBuf::from(format!("{}:\\", char::from(drive))),
        Prefix::VerbatimUNC(server, share) => {
            let mut unc = OsString::from(r"\\");
            unc.push(server);
            PathBuf::from(unc).join(share)
        }
        _ => return path,
    };
    normal.extend(parts.filter(|part| *part != Component::RootDir));
    normal
}
