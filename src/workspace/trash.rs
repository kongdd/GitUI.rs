use std::path::Path;

use anyhow::Result;

#[cfg(target_os = "macos")]
pub(super) fn put(path: &Path) -> Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt, ptr::NonNull};

    use objc2::rc::autoreleasepool;
    use objc2_foundation::{NSFileManager, NSURL};

    let path = CString::new(path.as_os_str().as_bytes())?;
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

#[cfg(windows)]
pub(super) fn put(path: &Path) -> Result<()> {
    Ok(trash::delete(path)?)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn put(_: &Path) -> Result<()> {
    anyhow::bail!("Moving files to Trash requires macOS");
}
