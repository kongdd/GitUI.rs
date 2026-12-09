#[cfg(target_os = "macos")]
pub(super) fn show(title: &str, message: &str) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSAlert, NSApplication};
    use objc2_foundation::NSString;

    eprintln!("{title}: {message}");
    let mtm = MainThreadMarker::new().expect("Startup errors are shown on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    #[allow(deprecated)] // `activate` requires macOS 14.
    app.activateIgnoringOtherApps(true);
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    alert.runModal();
}

#[cfg(windows)]
pub(super) fn show(title: &str, message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<_>>();
    let (title, message) = (wide(title), wide(message));
    unsafe {
        MessageBoxW(std::ptr::null_mut(), message.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR)
    };
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn show(title: &str, message: &str) {
    eprintln!("{title}: {message}");
}
