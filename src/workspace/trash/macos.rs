use std::{ffi::CString, fs, io, os::unix::fs::MetadataExt, path::Path, ptr::NonNull};

use anyhow::{Context, Result, ensure};
use objc2::rc::autoreleasepool;
use objc2_foundation::{NSFileManager, NSURL};

#[cfg(test)]
#[path = "../../../tests/workspace/trash.rs"]
mod tests;

pub(crate) fn put(path: &Path) -> Result<()> {
    let parent = path.parent().context("File has no parent")?.canonicalize()?;
    let path = parent.join(path.file_name().context("File has no name")?);
    if put_in_recycle(&path, volume_root(&parent)?)? {
        return Ok(());
    }
    put_native(&path)
}

fn volume_root(mut path: &Path) -> io::Result<&Path> {
    let device = path.metadata()?.dev();
    while let Some(parent) = path.parent() {
        if parent.metadata()?.dev() != device {
            break;
        }
        path = parent;
    }
    Ok(path)
}

fn put_in_recycle(path: &Path, volume: &Path) -> Result<bool> {
    let recycle = volume.join("#recycle");
    match recycle.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(error).with_context(|| format!("Inspecting {}", recycle.display()));
        }
    }
    ensure!(!path.starts_with(&recycle), "File is already in {}", recycle.display());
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

fn put_native(path: &Path) -> Result<()> {
    let path = CString::new(path.as_os_str().as_encoded_bytes())?;
    autoreleasepool(|_| {
        // The NUL-terminated path lives through the URL creation.
        let url = unsafe {
            NSURL::fileURLWithFileSystemRepresentation_isDirectory_relativeToURL(
                NonNull::new(path.as_ptr().cast_mut()).unwrap(),
                false,
                None,
            )
        };
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, None)
            .map_err(|error| anyhow::anyhow!("{}", error.localizedDescription()))
    })
}
