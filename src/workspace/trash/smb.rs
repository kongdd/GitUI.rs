use std::{ffi::OsStr, fs, io, path::Path};

use anyhow::{Context, Result, ensure};

#[cfg_attr(target_os = "macos", path = "smb/macos.rs")]
#[cfg_attr(windows, path = "smb/windows.rs")]
mod platform;

#[cfg(test)]
#[path = "../../../tests/workspace/trash.rs"]
mod tests;

pub(super) fn put(parent: &Path, name: &OsStr) -> Result<bool> {
    let Some((parent, root)) = platform::share(parent)? else { return Ok(false) };
    put_in_recycle(&parent.join(name), &root)
}

fn put_in_recycle(path: &Path, root: &Path) -> Result<bool> {
    let recycle = root.join("#recycle");
    match recycle.symlink_metadata() {
        Ok(metadata) if is_recycle_dir(&metadata) => {}
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(error).with_context(|| format!("Inspecting {}", recycle.display()));
        }
    }
    let relative = path.strip_prefix(root).context("File is outside the SMB share")?;
    ensure!(
        !relative.iter().next().is_some_and(|name| name.eq_ignore_ascii_case("#recycle")),
        "File is already in {}",
        recycle.display()
    );
    let name = path.file_name().context("File has no name")?;
    let folder = tempfile::Builder::new().prefix("gitui-").tempdir_in(&recycle)?.keep();
    let destination = folder.join(name);
    if let Err(error) = fs::rename(path, &destination) {
        // Only remove an empty folder; the server may have completed the rename.
        let _ = fs::remove_dir(folder);
        return Err(error).with_context(|| format!("Moving to {}", destination.display()));
    }
    Ok(true)
}

fn is_recycle_dir(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    metadata.is_dir()
}
