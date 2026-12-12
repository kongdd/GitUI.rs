use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr};

use windows_sys::{
    Win32::UI::{
        Controls::Dialogs::{GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW},
        WindowsAndMessaging::{MB_ICONERROR, MB_ICONINFORMATION, MessageBoxW},
    },
    core::w,
};

pub fn select_launcher() -> Option<PathBuf> {
    let mut file = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrTitle: w!("Locate GitUI's gitui-launcher.exe"),
        lpstrFilter: w!("GitUI launcher\0gitui-launcher.exe\0"),
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return None;
    }
    let len = file.iter().position(|&c| c == 0)?;
    let path = PathBuf::from(OsString::from_wide(&file[..len]));
    path.ends_with("gitui-launcher.exe").then_some(path)
}

pub fn show(result: &super::Result<String>) {
    let (message, icon) = match result {
        Ok(message) => (message.clone(), MB_ICONINFORMATION),
        Err(error) => (error.to_string(), MB_ICONERROR),
    };
    let message = message.encode_utf16().chain([0]).collect::<Vec<_>>();
    unsafe { MessageBoxW(ptr::null_mut(), message.as_ptr(), w!("GitUI for Herdr"), icon) };
}
