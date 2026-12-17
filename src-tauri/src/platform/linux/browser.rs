//! Chromium engines on Linux: package-manager installs on `PATH`.

use std::path::PathBuf;

use crate::platform::path_named;

pub(crate) fn chromium_candidates() -> Vec<PathBuf> {
    const PATH_NAMES: &[&str] = &[
        "google-chrome",
        "google-chrome-stable",
        "microsoft-edge",
        "chromium",
        "chromium-browser",
    ];
    path_named(PATH_NAMES)
}
