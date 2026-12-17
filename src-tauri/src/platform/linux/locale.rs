//! Linux user-interface language: the locale environment variables.

#[cfg(target_os = "linux")]
pub(crate) fn locale_tag() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|key| std::env::var(key).ok())
        // `zh_CN.UTF-8` -> `zh_CN`; the codeset never carries the language.
        .map(|value| value.split('.').next().unwrap_or_default().to_string())
}

/// Other unix desktops read nothing: the caller leaves `language` unset and
/// the frontend's own detection decides.
#[cfg(not(target_os = "linux"))]
pub(crate) fn locale_tag() -> Option<String> {
    None
}
