use std::{
    ffi::{CStr, CString, OsStr},
    io,
    mem::MaybeUninit,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

pub(super) fn share(parent: &Path) -> io::Result<Option<(PathBuf, PathBuf)>> {
    let path = CString::new(parent.as_os_str().as_bytes())?;
    let mut info = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: path is NUL-terminated; statfs initializes info on success.
    let info = unsafe {
        if libc::statfs(path.as_ptr(), info.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        info.assume_init()
    };
    // SAFETY: statfs returns both fields as NUL-terminated strings.
    let (kind, mount) = unsafe {
        (CStr::from_ptr(info.f_fstypename.as_ptr()), CStr::from_ptr(info.f_mntonname.as_ptr()))
    };
    if kind.to_bytes() != b"smbfs" {
        return Ok(None);
    }
    let root = Path::new(OsStr::from_bytes(mount.to_bytes())).canonicalize()?;
    Ok(Some((parent.to_owned(), root)))
}
