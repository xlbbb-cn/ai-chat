//! The last-resort start-failure box: a native message box, the only thing
//! that works with no app handle, no window and no console.

pub(crate) fn fatal_dialog(title: &str, body: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST,
    };
    let caption = wide(title);
    let text = wide(body);
    // SAFETY: both buffers are NUL-terminated UTF-16 that outlive the call;
    // a null owner makes it a free-standing box, which is what we need
    // before any window exists. Topmost, because the app has no window the
    // user would notice otherwise.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST,
        );
    }
}

fn wide(text: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
