//! Console attachment for the Windows `gitui` command.

use std::{
    ffi::OsString,
    sync::atomic::{AtomicBool, Ordering},
};

static ATTACHED: AtomicBool = AtomicBool::new(false);

pub(super) fn attach_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

    let attached = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) != 0 };
    ATTACHED.store(attached, Ordering::Relaxed);
}

pub(super) fn detach_console() {
    use windows_sys::Win32::System::Console::FreeConsole;

    if attached() && unsafe { FreeConsole() } == 0 {
        fail(&std::io::Error::last_os_error().to_string());
    }
    ATTACHED.store(false, Ordering::Relaxed);
}

pub(super) fn args() -> Vec<OsString> {
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    if attached()
        && args.is_empty()
        && let Ok(cwd) = std::env::current_dir()
    {
        args.push(cwd.into_os_string());
    }
    args
}

pub(super) fn fail(message: &str) -> ! {
    if attached() {
        eprintln!("{message}");
    } else {
        crate::startup_error::show("GitUI", message);
    }
    std::process::exit(2);
}

fn attached() -> bool {
    ATTACHED.load(Ordering::Relaxed)
}
