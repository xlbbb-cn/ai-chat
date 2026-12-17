//! macOS user-interface language: the global `AppleLocale` preference.

pub(crate) fn locale_tag() -> Option<String> {
    // No Foundation binding in this build and this runs at most once per
    // install, so read the global preference through the system tool.
    let output = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLocale"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}
