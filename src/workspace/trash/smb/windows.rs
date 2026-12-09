use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io,
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Component, Path, PathBuf, Prefix},
};

use anyhow::{Context, Result, bail};
use windows_sys::Win32::{
    Foundation::{ERROR_MORE_DATA, NO_ERROR},
    NetworkManagement::WNet::WNetGetConnectionW,
    Storage::{
        FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_REMOTE_PROTOCOL_INFO, FileRemoteProtocolInfo,
            GetDriveTypeW, GetFileInformationByHandleEx,
        },
        InstallableFileSystems::WNNC_NET_LANMAN,
    },
    System::WindowsProgramming::{DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE},
};

pub(super) fn share(parent: &Path) -> Result<Option<(PathBuf, PathBuf)>> {
    let directory =
        OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(parent)?;
    resolve_share(parent, is_smb(&directory))
}

pub(super) fn resolve_share(
    parent: &Path,
    protocol: io::Result<bool>,
) -> Result<Option<(PathBuf, PathBuf)>> {
    match protocol {
        Ok(true) => {}
        Ok(false) => return Ok(None),
        // Local file systems need not support remote protocol queries.
        Err(_) if is_local_drive(parent) => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("Detecting SMB for {}", parent.display()));
        }
    }
    let Some(Component::Prefix(prefix)) = parent.components().next() else {
        bail!("Cannot determine the SMB share for {}", parent.display())
    };
    let path = match prefix.kind() {
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => parent.to_owned(),
        Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
            let drive_root = parent.ancestors().last().unwrap();
            mapped_share(drive)?.join(parent.strip_prefix(drive_root)?)
        }
        _ => bail!("Cannot determine the SMB share for {}", parent.display()),
    };
    let root = unc_root(&path).context("Expected an SMB UNC path")?.to_owned();
    Ok(Some((path, root)))
}

fn is_local_drive(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else { return false };
    let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else { return false };
    let root = [u16::from(drive), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: root is a NUL-terminated UTF-16 drive root.
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    matches!(kind, DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_CDROM | DRIVE_RAMDISK)
}

fn is_smb(directory: &File) -> io::Result<bool> {
    let mut info = FILE_REMOTE_PROTOCOL_INFO::default();
    // SAFETY: the open handle and writable output buffer live through the call.
    let found = unsafe {
        GetFileInformationByHandleEx(
            directory.as_raw_handle(),
            FileRemoteProtocolInfo,
            (&mut info as *mut FILE_REMOTE_PROTOCOL_INFO).cast(),
            size_of::<FILE_REMOTE_PROTOCOL_INFO>() as u32,
        )
    };
    if found == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info.Protocol == WNNC_NET_LANMAN)
}

fn mapped_share(drive: u8) -> io::Result<PathBuf> {
    let name = [u16::from(drive), u16::from(b':'), 0];
    let mut path = vec![0u16; 260];
    loop {
        let mut len = path.len() as u32;
        // SAFETY: name is NUL-terminated and path has len writable UTF-16 code units.
        match unsafe { WNetGetConnectionW(name.as_ptr(), path.as_mut_ptr(), &mut len) } {
            NO_ERROR => {
                let len = path.iter().position(|unit| *unit == 0).unwrap_or(path.len());
                return Ok(OsString::from_wide(&path[..len]).into());
            }
            ERROR_MORE_DATA => path.resize(len as usize, 0),
            error => return Err(io::Error::from_raw_os_error(error as i32)),
        }
    }
}

pub(super) fn unc_root(path: &Path) -> Option<&Path> {
    let Some(Component::Prefix(prefix)) = path.components().next() else { return None };
    match prefix.kind() {
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => path.ancestors().last(),
        _ => None,
    }
}
