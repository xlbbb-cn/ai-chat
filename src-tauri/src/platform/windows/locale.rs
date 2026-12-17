//! Windows user-interface language: the user's UI language (`GetUserDefaultUILanguage`).

pub(crate) fn locale_tag() -> Option<String> {
    use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};

    // LOCALE_NAME_MAX_LENGTH. The call reports the length including the NUL.
    let mut buffer = [0u16; 85];
    // The user's UI language (what Explorer and Settings themselves use), not
    // the formatting locale: a config may prefer en-US while the UI is Chinese.
    let langid = unsafe { GetUserDefaultUILanguage() };
    // A LANGID is an LCID with the default sort order.
    let len =
        unsafe { LCIDToLocaleName(langid as u32, buffer.as_mut_ptr(), buffer.len() as i32, 0) };
    if len <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..len as usize - 1]))
}
