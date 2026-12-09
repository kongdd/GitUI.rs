use std::{ffi::CString, path::Path, ptr::NonNull};

use anyhow::Result;
use objc2::rc::autoreleasepool;
use objc2_foundation::{NSFileManager, NSURL};

pub(super) fn put(path: &Path) -> Result<()> {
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
