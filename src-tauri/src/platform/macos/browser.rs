//! Chromium engines on macOS: app bundles in `/Applications`, then `PATH`.

use std::path::PathBuf;

use crate::platform::path_named;

pub(crate) fn chromium_candidates() -> Vec<PathBuf> {
    const ABSOLUTE: &[&str] = &[
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
    ];
    const PATH_NAMES: &[&str] = &[
        "google-chrome",
        "google-chrome-stable",
        "microsoft-edge",
        "chromium",
        "chromium-browser",
    ];
    let mut out: Vec<PathBuf> = ABSOLUTE.iter().map(PathBuf::from).collect();
    out.extend(path_named(PATH_NAMES));
    out
}
